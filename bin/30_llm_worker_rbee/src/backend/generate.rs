//! The token generation loop

use super::inference::CandleInferenceBackend;
use super::sampling;
use crate::common::SamplingConfig;
use crate::engine::Progress;
use crate::token_output_stream::TokenOutputStream;
use anyhow::{bail, Context, Result};
use candle_core::{DType, Device, Tensor};
use rbee_contract::{Finish, InferReport};
use tokio_util::sync::CancellationToken;

/// Generate a completion for `prompt`, passing text to `emit` as it is produced.
///
/// `cancel` is looked at before the prompt and before each token, and makes this an error. `progress` is marked after
/// each. `add_special_tokens` should be `false` when the prompt was produced by a chat template, which already contains
/// the BOS token.
pub fn generate(
    backend: &mut CandleInferenceBackend,
    prompt: &str,
    add_special_tokens: bool,
    config: &SamplingConfig,
    cancel: &CancellationToken,
    progress: &Progress,
    mut emit: impl FnMut(String),
) -> Result<InferReport> {
    let encoding = backend
        .tokenizer
        .encode(prompt, add_special_tokens)
        .map_err(|e| anyhow::anyhow!("Tokenization failed: {e}"))?;
    let mut tokens = encoding.get_ids().to_vec();
    let prompt_len = tokens.len();
    if prompt_len == 0 {
        bail!("Prompt is empty after tokenization");
    }

    let context_len = backend.model.capabilities().max_context_length;
    if prompt_len >= context_len {
        bail!("Prompt is {prompt_len} tokens but the model's context length is {context_len}");
    }
    let max_new = (config.max_tokens as usize).min(context_len - prompt_len);

    backend.model.reset_cache().context("Failed to reset KV cache")?;

    let mut logits_processor = sampling::create_logits_processor(config);
    let mut decoder = TokenOutputStream::new(&backend.tokenizer);
    let mut stops = StopFilter::new(&config.stop_strings);
    let report = |finish, tokens: &[u32]| InferReport {
        finish,
        prompt_tokens: prompt_len as u32,
        completion_tokens: (tokens.len() - prompt_len) as u32,
    };

    for step in 0..max_new {
        if cancel.is_cancelled() {
            bail!("Cancelled");
        }
        // The first step feeds the whole prompt; later steps feed only the newest token,
        // at its absolute position so the KV cache and rotary embeddings line up.
        let (input, index_pos) = if step == 0 {
            (&tokens[..], 0)
        } else {
            (&tokens[tokens.len() - 1..], tokens.len() - 1)
        };
        let input_ids = Tensor::new(input, &backend.device)?.unsqueeze(0)?;
        let logits = backend.model.forward(&input_ids, index_pos)?;
        let logits = last_position_logits(&logits)?.to_dtype(DType::F32)?;

        let logits = if config.repetition_penalty == 1.0 {
            logits
        } else {
            let start = tokens.len().saturating_sub(config.repeat_last_n);
            apply_repeat_penalty(&logits, config.repetition_penalty, &tokens[start..])?
        };

        // Waits for a GPU to finish the forward pass
        let next = logits_processor.sample(&logits)?;
        progress.mark();
        if backend.eos_tokens.contains(&next) {
            let finish = flush(&decoder, &mut stops, &mut emit, Finish::Stop)?;
            return Ok(report(finish, &tokens));
        }
        tokens.push(next);

        if let Some(text) = decoder.next_token(next)? {
            let (out, hit_stop) = stops.push(&text);
            if !out.is_empty() {
                emit(out);
            }
            if hit_stop {
                return Ok(report(Finish::Stop, &tokens));
            }
        }
    }

    let finish = flush(&decoder, &mut stops, &mut emit, Finish::Length)?;
    Ok(report(finish, &tokens))
}

/// Emit text still buffered in the decoder and the stop filter
fn flush(
    decoder: &TokenOutputStream,
    stops: &mut StopFilter,
    emit: &mut impl FnMut(String),
    finish: Finish,
) -> Result<Finish> {
    let mut out = String::new();
    if let Some(rest) = decoder.decode_rest()? {
        let (text, hit_stop) = stops.push(&rest);
        out.push_str(&text);
        if hit_stop {
            if !out.is_empty() {
                emit(out);
            }
            return Ok(Finish::Stop);
        }
    }
    out.push_str(&stops.finish());
    if !out.is_empty() {
        emit(out);
    }
    Ok(finish)
}

/// Logits for the last position, whether the model returned `[1, seq, vocab]`,
/// `[1, vocab]` or `[vocab]`
fn last_position_logits(logits: &Tensor) -> Result<Tensor> {
    let mut logits = logits.clone();
    while logits.rank() > 1 {
        let n = logits.dim(0)?;
        logits = logits.get(n - 1)?;
    }
    Ok(logits)
}

/// Divide positive logits (and multiply negative ones) of recently seen tokens by `penalty`
fn apply_repeat_penalty(logits: &Tensor, penalty: f32, context: &[u32]) -> Result<Tensor> {
    let device = logits.device().clone();
    let mut values = logits.to_device(&Device::Cpu)?.to_vec1::<f32>()?;
    let mut seen = std::collections::HashSet::new();
    for &token in context {
        if seen.insert(token) {
            if let Some(v) = values.get_mut(token as usize) {
                *v = if *v >= 0.0 { *v / penalty } else { *v * penalty };
            }
        }
    }
    let len = values.len();
    Ok(Tensor::from_vec(values, len, &device)?)
}

/// Holds back just enough streamed text to detect stop strings that span chunks.
pub struct StopFilter {
    stops: Vec<String>,
    pending: String,
    hold: usize,
}

impl StopFilter {
    /// Create a filter for the given stop strings (empty strings are ignored)
    pub fn new(stops: &[String]) -> Self {
        let stops: Vec<String> = stops.iter().filter(|s| !s.is_empty()).cloned().collect();
        let hold = stops.iter().map(|s| s.len()).max().unwrap_or(1).saturating_sub(1);
        Self { stops, pending: String::new(), hold }
    }

    /// Add text; returns what can be emitted now and whether a stop string was reached.
    /// Text from the stop string onwards is never returned.
    pub fn push(&mut self, text: &str) -> (String, bool) {
        self.pending.push_str(text);
        if let Some(at) = self.stops.iter().filter_map(|s| self.pending.find(s.as_str())).min() {
            let out = self.pending[..at].to_string();
            self.pending.clear();
            return (out, true);
        }
        let mut keep_from = self.pending.len().saturating_sub(self.hold);
        while !self.pending.is_char_boundary(keep_from) {
            keep_from -= 1;
        }
        let out = self.pending[..keep_from].to_string();
        self.pending.drain(..keep_from);
        (out, false)
    }

    /// Text still held back once generation has ended
    pub fn finish(&mut self) -> String {
        std::mem::take(&mut self.pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(stops: &[&str], chunks: &[&str]) -> (String, bool) {
        let stops: Vec<String> = stops.iter().map(|s| s.to_string()).collect();
        let mut f = StopFilter::new(&stops);
        let mut out = String::new();
        for c in chunks {
            let (text, hit) = f.push(c);
            out.push_str(&text);
            if hit {
                return (out, true);
            }
        }
        out.push_str(&f.finish());
        (out, false)
    }

    #[test]
    fn passes_text_through_without_stops() {
        assert_eq!(run(&[], &["Hel", "lo", " world"]), ("Hello world".into(), false));
    }

    #[test]
    fn stops_before_the_stop_string() {
        assert_eq!(run(&["\nUser:"], &["Hi there", "!\nUs", "er: next"]), ("Hi there!".into(), true));
    }

    #[test]
    fn earliest_stop_wins() {
        assert_eq!(run(&["b", "a"], &["xxab"]), ("xx".into(), true));
    }

    #[test]
    fn partial_stop_at_end_is_released() {
        assert_eq!(run(&["STOP"], &["ok ST"]), ("ok ST".into(), false));
    }

    #[test]
    fn holds_back_on_char_boundaries() {
        assert_eq!(run(&["xyz"], &["héé", "é"]), ("hééé".into(), false));
    }

    #[test]
    fn repeat_penalty_scales_seen_tokens() {
        let logits = Tensor::new(&[2.0f32, -2.0, 1.0], &Device::Cpu).unwrap();
        let out = apply_repeat_penalty(&logits, 2.0, &[0, 1, 1]).unwrap().to_vec1::<f32>().unwrap();
        assert_eq!(out, vec![1.0, -4.0, 1.0]);
    }

    #[test]
    fn last_position_logits_handles_all_shapes() {
        let t = Tensor::new(&[[[1f32, 2.], [3., 4.]]], &Device::Cpu).unwrap();
        assert_eq!(last_position_logits(&t).unwrap().to_vec1::<f32>().unwrap(), vec![3., 4.]);
        let t = Tensor::new(&[[5f32, 6.]], &Device::Cpu).unwrap();
        assert_eq!(last_position_logits(&t).unwrap().to_vec1::<f32>().unwrap(), vec![5., 6.]);
    }
}
