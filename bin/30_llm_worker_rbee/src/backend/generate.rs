//! The token generation loop

use super::inference::CandleInferenceBackend;
use super::model::LanguageModel;
use super::sampling;
use crate::common::SamplingConfig;
use crate::engine::Progress;
use crate::token_output_stream::TokenOutputStream;
use anyhow::{bail, Context, Result};
use candle_core::{Device, Tensor};
use rbee_contract::{ErrorCode, Finish, InferReport, JobError};
use tokio_util::sync::CancellationToken;

/// Generate a completion for `prompt`, passing text to `emit` as it is produced.
///
/// `cancel` is looked at before each chunk of the prompt and before each token, and makes this an error. `progress` is
/// marked after each. After an error, as when the device has no memory left, the next completion works again.
/// `add_special_tokens` should be `false` when the prompt was produced by a chat template, which already contains
/// the BOS token.
pub fn generate(
    backend: &mut CandleInferenceBackend<impl LanguageModel>,
    prompt: &str,
    add_special_tokens: bool,
    config: &SamplingConfig,
    cancel: &CancellationToken,
    progress: &Progress,
    emit: impl FnMut(String),
) -> Result<InferReport> {
    // An answer that panicked left its tokens.
    backend.model.reset();
    let answer = complete(backend, prompt, add_special_tokens, config, cancel, progress, emit);
    if answer.is_err() {
        backend.model.reset();
    }
    answer
}

fn complete(
    backend: &mut CandleInferenceBackend<impl LanguageModel>,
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

    let context = backend.model.context();
    if prompt_len >= context {
        let message = format!(
            "The prompt has {prompt_len} tokens, and this worker takes at most {}: its context is {context} tokens, \
             the answer included",
            context - 1
        );
        bail!(JobError::new(ErrorCode::InvalidRequest, message));
    }
    let max_new = (config.max_tokens as usize).min(context - prompt_len);

    let mut logits_processor = sampling::create_logits_processor(config);
    let mut decoder = TokenOutputStream::new(&backend.tokenizer);
    let mut stops = StopFilter::new(&config.stop_strings);
    let report = |finish, tokens: &[u32]| InferReport {
        finish,
        prompt_tokens: prompt_len as u32,
        completion_tokens: (tokens.len() - prompt_len) as u32,
    };

    let chunk_len = backend.model.chunk();
    let mut position = 0;
    for _ in 0..max_new {
        // First the whole prompt, and later only the newest token
        let mut logits = None;
        for chunk in tokens[position..].chunks(chunk_len) {
            if cancel.is_cancelled() {
                bail!("Cancelled");
            }
            logits = Some(backend.model.forward(chunk, position)?);
            progress.mark();
            position += chunk.len();
        }
        let logits = logits.context("There was no token to go on from")?;

        let logits = if config.repetition_penalty == 1.0 {
            logits
        } else {
            let start = tokens.len().saturating_sub(config.repeat_last_n);
            apply_repeat_penalty(&logits, config.repetition_penalty, &tokens[start..])?
        };

        let next = logits_processor.sample(&logits)?;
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
    use crate::backend::gguf_tokenizer::tests::spm_metadata;
    use crate::backend::gguf_tokenizer::tokenizer_from_metadata;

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

    /// Goes through a list of tokens as its answer, and notes what it is asked to compute
    struct Fake {
        context: usize,
        chunk: usize,
        answer: Vec<u32>,
        /// First position and length of each chunk
        chunks: Vec<(usize, usize)>,
        resets: usize,
        /// Fails or cancels at the chunk with this number
        fail_at: Option<usize>,
        cancel_at: Option<usize>,
        cancel: CancellationToken,
        marks: tokio::sync::watch::Receiver<(crate::engine::Phase, std::time::Instant)>,
    }

    impl LanguageModel for Fake {
        fn context(&self) -> usize {
            self.context
        }

        fn chunk(&self) -> usize {
            self.chunk
        }

        fn forward(&mut self, tokens: &[u32], position: usize) -> Result<Tensor> {
            assert_eq!(self.marks.has_changed().unwrap(), !self.chunks.is_empty(), "a mark after each chunk");
            self.marks.mark_unchanged();
            let number = self.chunks.len();
            self.chunks.push((position, tokens.len()));
            if self.cancel_at == Some(number) {
                self.cancel.cancel();
            }
            if self.fail_at == Some(number) {
                bail!("out of memory");
            }
            let next = self.answer.get(self.chunks.iter().filter(|(_, length)| *length == 1).count());
            let mut logits = [0f32; 24];
            logits[next.copied().unwrap_or(LETTER) as usize] = 1.;
            Ok(Tensor::new(&logits, &Device::Cpu)?)
        }

        fn reset(&mut self) {
            self.resets += 1;
        }
    }

    /// Of the vocabulary of [`spm_metadata`]
    const LETTER: u32 = 6;
    const END: u32 = 2;

    struct Run {
        backend: CandleInferenceBackend<Fake>,
        progress: Progress,
        cancel: CancellationToken,
    }

    impl Run {
        fn new(context: usize, answer: &[u32]) -> Self {
            let (progress, cancel) = (Progress::new(), CancellationToken::new());
            let model = Fake {
                context,
                chunk: 512,
                answer: answer.to_vec(),
                chunks: Vec::new(),
                resets: 0,
                fail_at: None,
                cancel_at: None,
                cancel: cancel.clone(),
                marks: progress.0.subscribe(),
            };
            let tokenizer = tokenizer_from_metadata(&spm_metadata()).unwrap();
            let backend = CandleInferenceBackend { model, tokenizer, eos_tokens: vec![END], chat_template: None };
            Self { backend, progress, cancel }
        }

        /// The answer to a prompt of `length` tokens
        fn ask(&mut self, length: usize, max_tokens: u32) -> Result<(String, InferReport)> {
            let model = &mut self.backend.model;
            (model.chunks, model.resets) = (Vec::new(), 0);
            model.marks.mark_unchanged();
            // The space before the text is a token too.
            let prompt = "h".repeat(length - 1);
            let config = SamplingConfig { temperature: 0., max_tokens, ..Default::default() };
            let mut text = String::new();
            let emit = |part: String| text.push_str(&part);
            let report = generate(&mut self.backend, &prompt, false, &config, &self.cancel, &self.progress, emit)?;
            Ok((text, report))
        }
    }

    fn report(finish: Finish, prompt_tokens: u32, completion_tokens: u32) -> InferReport {
        InferReport { finish, prompt_tokens, completion_tokens }
    }

    #[test]
    fn a_prompt_goes_in_chunks_and_an_answer_token_by_token() {
        let mut run = Run::new(8192, &[LETTER, LETTER, END]);
        let (text, answer) = run.ask(1100, 10).unwrap();
        assert_eq!((text.as_str(), answer), ("hh", report(Finish::Stop, 1100, 2)));
        assert_eq!(run.backend.model.chunks, [(0, 512), (512, 512), (1024, 76), (1100, 1), (1101, 1)]);
        assert_eq!(run.backend.model.resets, 1);
        assert!(run.backend.model.marks.has_changed().unwrap());

        run.ask(1024, 1).unwrap();
        assert_eq!(run.backend.model.chunks, [(0, 512), (512, 512)]);

        run.backend.model.chunk = 16;
        run.ask(40, 1).unwrap();
        assert_eq!(run.backend.model.chunks, [(0, 16), (16, 16), (32, 8)]);
    }

    #[test]
    fn an_answer_ends_with_max_tokens_or_the_context() {
        let mut run = Run::new(20, &[]);
        assert_eq!(run.ask(10, 3).unwrap().1, report(Finish::Length, 10, 3));
        assert_eq!(run.ask(10, 500).unwrap().1, report(Finish::Length, 10, 10));
        assert_eq!(run.backend.model.chunks.last(), Some(&(18, 1)));
        assert_eq!(run.ask(19, 500).unwrap().1, report(Finish::Length, 19, 1));

        let error = run.ask(20, 500).unwrap_err().downcast::<JobError>().unwrap();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert!(error.message.contains("20 tokens") && error.message.contains("at most 19"), "{error}");
        assert!(run.backend.model.chunks.is_empty());
    }

    #[test]
    fn a_cancel_ends_a_prompt_between_its_chunks() {
        let mut run = Run::new(8192, &[]);
        run.backend.model.cancel_at = Some(1);
        assert_eq!(run.ask(5000, 10).unwrap_err().to_string(), "Cancelled");
        assert_eq!(run.backend.model.chunks, [(0, 512), (512, 512)]);
        assert_eq!(run.backend.model.resets, 2, "its memory is free");
    }

    #[test]
    fn a_device_without_memory_fails_one_request() {
        let mut run = Run::new(8192, &[LETTER, END]);
        for chunk in [0, 2, 3] {
            run.backend.model.fail_at = Some(chunk);
            assert_eq!(run.ask(1100, 10).unwrap_err().to_string(), "out of memory");
            assert_eq!(run.backend.model.resets, 2, "its memory is free");
            run.backend.model.fail_at = None;
            assert_eq!(run.ask(1100, 10).unwrap().0, "h");
        }
    }
}
