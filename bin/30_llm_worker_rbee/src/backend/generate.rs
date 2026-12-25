//! The token generation loop

use super::model::LanguageModel;
use super::text::{Prompt, TextFormat};
use crate::engine::Progress;
use crate::sampling::SamplingConfig;
use anyhow::{bail, Context, Result};
use candle_transformers::utils::apply_repeat_penalty;
use rbee_contract::{ErrorCode, Finish, InferReport, JobError};
use tokio_util::sync::CancellationToken;

/// How many of the last tokens the repetition penalty is for
const REPEAT_LAST_N: usize = 64;

/// Frees the memory of an answer however it ends, also by a panic.
struct Answering<'a, M: LanguageModel>(&'a mut M);

impl<M: LanguageModel> Drop for Answering<'_, M> {
    fn drop(&mut self) {
        self.0.reset();
    }
}

/// Generate a completion for `prompt`, passing text to `emit` as it is produced.
///
/// `cancel` is looked at before each chunk of the prompt and before each token, and makes this an error. `progress` is
/// marked after each. After an error, as when the device has no memory left, the next completion works again.
pub fn generate(
    model: &mut impl LanguageModel,
    text: &TextFormat,
    prompt: Prompt,
    config: &SamplingConfig,
    cancel: &CancellationToken,
    progress: &Progress,
    mut emit: impl FnMut(String),
) -> Result<InferReport> {
    let Answering(model) = &mut Answering(model);
    let Prompt { tokens: prompt, stops } = prompt;
    let prompt_len = prompt.len();
    if prompt_len == 0 {
        bail!(JobError::new(ErrorCode::InvalidRequest, "The prompt is empty"));
    }

    let context = model.context();
    if prompt_len >= context {
        let message = format!(
            "The prompt has {prompt_len} tokens, and this worker takes at most {}: its context is {context} tokens, \
             the answer included",
            context - 1
        );
        bail!(JobError::new(ErrorCode::InvalidRequest, message));
    }
    let max_new = (config.max_tokens as usize).min(context - prompt_len);

    let mut logits_processor = config.logits_processor();
    let mut decoder = text.decoder(&prompt);
    let mut stops = StopFilter::new(config.stop.iter().chain(&stops));
    let mut tokens = prompt;
    let report = |finish, tokens: &[u32]| InferReport {
        finish,
        prompt_tokens: prompt_len as u32,
        completion_tokens: (tokens.len() - prompt_len) as u32,
    };
    let mut emit = |text: String| {
        if !text.is_empty() {
            emit(text);
        }
    };

    let chunk_len = model.chunk();
    let mut position = 0;
    let mut finish = Finish::Length;
    for _ in 0..max_new {
        // First the whole prompt, and later only the newest token
        let mut logits = None;
        for chunk in tokens[position..].chunks(chunk_len) {
            if cancel.is_cancelled() {
                bail!("Cancelled");
            }
            logits = Some(model.forward(chunk, position)?);
            progress.mark();
            position += chunk.len();
        }
        let logits = logits.context("There was no token to go on from")?;

        let logits = if config.repetition_penalty == 1.0 {
            logits
        } else {
            let start = tokens.len().saturating_sub(REPEAT_LAST_N);
            apply_repeat_penalty(&logits, config.repetition_penalty, &tokens[start..])?
        };

        let next = logits_processor.sample(&logits)?;
        if text.is_end(next) {
            finish = Finish::Stop;
            break;
        }
        tokens.push(next);

        let (out, hit_stop) = stops.push(&decoder.push(next));
        emit(out);
        if hit_stop {
            return Ok(report(Finish::Stop, &tokens));
        }
    }

    emit(stops.finish());
    Ok(report(finish, &tokens))
}

/// Holds back the text that can be the start of a stop string
pub struct StopFilter {
    stops: Vec<String>,
    pending: String,
}

impl StopFilter {
    /// Create a filter for the given stop strings (empty strings are ignored)
    pub fn new<'a>(stops: impl IntoIterator<Item = &'a String>) -> Self {
        Self { stops: stops.into_iter().filter(|s| !s.is_empty()).cloned().collect(), pending: String::new() }
    }

    /// Add text; returns what can be emitted now and whether a stop string was reached.
    /// Text from the stop string onwards is never returned.
    pub fn push(&mut self, text: &str) -> (String, bool) {
        self.pending.push_str(text);
        if let Some(at) = self.stops.iter().filter_map(|s| self.pending.find(s.as_str())).min() {
            self.pending.truncate(at);
            return (std::mem::take(&mut self.pending), true);
        }
        let can_start = |at: &usize| self.stops.iter().any(|stop| stop.starts_with(&self.pending[*at..]));
        let keep_from = self.pending.char_indices().map(|(at, _)| at).find(can_start).unwrap_or(self.pending.len());
        let held = self.pending.split_off(keep_from);
        (std::mem::replace(&mut self.pending, held), false)
    }

    /// Text still held back once generation has ended
    pub fn finish(&mut self) -> String {
        std::mem::take(&mut self.pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::gguf_tokenizer::tests::{llama2, with};
    use candle_core::quantized::gguf_file::Value;
    use candle_core::{Device, Tensor};
    use rbee_contract::{ChatMessage, Input, Role, Sampling};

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
    fn holds_back_only_what_can_become_a_stop() {
        let mut filter = StopFilter::new(&["\nUser:".into(), "end".into()]);
        for (text, given) in [("Hi. ", "Hi. "), ("a\n", "a"), ("U", ""), ("x", "\nUx"), ("en", ""), ("en", "en")] {
            assert_eq!(filter.push(text), (given.into(), false), "{text}");
        }
        assert_eq!(filter.push("d of"), (String::new(), true));
    }

    /// Goes through a list of tokens as its answer, and notes what it is asked to compute
    struct Fake {
        context: usize,
        chunk: usize,
        answer: Vec<u32>,
        /// First position and length of each chunk
        chunks: Vec<(usize, usize)>,
        /// Tokens that it holds
        held: usize,
        /// Fails, panics or cancels at the chunk with this number
        fail_at: Option<usize>,
        panic_at: Option<usize>,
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
            assert_eq!(self.held, position);
            self.held += tokens.len();
            if self.cancel_at == Some(number) {
                self.cancel.cancel();
            }
            if self.fail_at == Some(number) {
                bail!("out of memory");
            }
            assert!(self.panic_at != Some(number), "a panic");
            let next = self.answer.get(self.chunks.iter().filter(|(_, length)| *length == 1).count());
            let mut logits = [0f32; 64];
            logits[OTHER as usize] = 10.;
            logits[next.copied().unwrap_or(LETTER) as usize] = 20.;
            Ok(Tensor::new(&logits, &Device::Cpu)?)
        }

        fn reset(&mut self) {
            self.held = 0;
        }
    }

    /// Of the vocabulary of [`llama2`]
    const LETTER: u32 = 12;
    const OTHER: u32 = 13;
    const END: u32 = 2;

    struct Run {
        model: Fake,
        text: TextFormat,
        stop: Vec<String>,
        penalty: f32,
        progress: Progress,
        cancel: CancellationToken,
    }

    impl Run {
        fn new(context: usize, answer: &[u32]) -> Self {
            let (progress, cancel) = (Progress::default(), CancellationToken::new());
            let model = Fake {
                context,
                chunk: 512,
                answer: answer.to_vec(),
                chunks: Vec::new(),
                held: 0,
                fail_at: None,
                panic_at: None,
                cancel_at: None,
                cancel: cancel.clone(),
                marks: progress.0.subscribe(),
            };
            let text = TextFormat::from_gguf(&llama2()).unwrap();
            Self { model, text, stop: Vec::new(), penalty: 1., progress, cancel }
        }

        /// The answer to a prompt of `length` tokens
        fn ask(&mut self, length: usize, max_tokens: u32) -> Result<(String, InferReport)> {
            self.answer(Prompt { tokens: vec![LETTER; length], stops: Vec::new() }, max_tokens)
        }

        fn answer(&mut self, prompt: Prompt, max_tokens: u32) -> Result<(String, InferReport)> {
            self.model.chunks = Vec::new();
            self.model.marks.mark_unchanged();
            let mut config = SamplingConfig::resolve(Sampling::default()).unwrap();
            (config.temperature, config.max_tokens, config.stop) = (0., max_tokens, self.stop.clone());
            config.repetition_penalty = self.penalty;
            let mut text = String::new();
            let emit = |part: String| text.push_str(&part);
            let report = generate(&mut self.model, &self.text, prompt, &config, &self.cancel, &self.progress, emit);
            assert_eq!(self.model.held, 0, "its memory is free");
            Ok((text, report?))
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
        assert_eq!(run.model.chunks, [(0, 512), (512, 512), (1024, 76), (1100, 1), (1101, 1)]);
        assert!(run.model.marks.has_changed().unwrap());

        run.ask(1024, 1).unwrap();
        assert_eq!(run.model.chunks, [(0, 512), (512, 512)]);

        run.model.chunk = 16;
        run.ask(40, 1).unwrap();
        assert_eq!(run.model.chunks, [(0, 16), (16, 16), (32, 8)]);
    }

    #[test]
    fn an_answer_ends_with_max_tokens_or_the_context() {
        let mut run = Run::new(20, &[]);
        assert_eq!(run.ask(10, 3).unwrap().1, report(Finish::Length, 10, 3));
        assert_eq!(run.ask(10, 500).unwrap().1, report(Finish::Length, 10, 10));
        assert_eq!(run.model.chunks.last(), Some(&(18, 1)));
        assert_eq!(run.ask(19, 500).unwrap().1, report(Finish::Length, 19, 1));

        let error = run.ask(20, 500).unwrap_err().downcast::<JobError>().unwrap();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert!(error.message.contains("20 tokens") && error.message.contains("at most 19"), "{error}");
        assert!(run.model.chunks.is_empty());
    }

    #[test]
    fn a_cancel_ends_a_prompt_between_its_chunks() {
        let mut run = Run::new(8192, &[]);
        run.model.cancel_at = Some(1);
        assert_eq!(run.ask(5000, 10).unwrap_err().to_string(), "Cancelled");
        assert_eq!(run.model.chunks, [(0, 512), (512, 512)]);
    }

    #[test]
    fn a_device_without_memory_fails_one_request() {
        let mut run = Run::new(8192, &[LETTER, END]);
        for chunk in [0, 2, 3] {
            run.model.fail_at = Some(chunk);
            assert_eq!(run.ask(1100, 10).unwrap_err().to_string(), "out of memory");
            run.model.fail_at = None;
            assert_eq!(run.ask(1100, 10).unwrap().0, "h");
        }
    }

    #[test]
    fn an_answer_that_panics_leaves_nothing_behind() {
        let mut run = Run::new(8192, &[]);
        run.model.panic_at = Some(3);
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run.ask(1100, 10))).is_err());
        assert_eq!((run.model.chunks.len(), run.model.held), (4, 0));
    }

    #[test]
    fn a_penalty_makes_the_last_tokens_less_likely() {
        let mut run = Run::new(8192, &[]);
        assert_eq!(run.ask(1, 2).unwrap().0, "hh");
        // 20 / 3 is less than the 10 of the other one, which then has its own penalty.
        run.penalty = 3.;
        assert_eq!(run.ask(1, 2).unwrap().0, "ih");
    }

    #[test]
    fn every_penalty_and_temperature_that_is_accepted_gives_an_answer() {
        for (penalty, temperature) in [(0.01, 1e-7), (0.01, 0.7), (100., 1e-7), (100., 2.)] {
            let sampling =
                Sampling { repetition_penalty: Some(penalty), temperature: Some(temperature), ..Default::default() };
            let config = SamplingConfig { max_tokens: 5, ..SamplingConfig::resolve(sampling).unwrap() };
            let Run { mut model, text, progress, cancel, .. } = Run::new(8192, &[]);
            let prompt = Prompt { tokens: vec![LETTER], stops: Vec::new() };
            let answer = generate(&mut model, &text, prompt, &config, &cancel, &progress, |_| ());
            assert!(answer.is_ok(), "{penalty} {temperature}: {answer:?}");
        }
    }

    #[test]
    fn a_stop_string_over_two_tokens_is_never_shown() {
        let [slash, less, more, he, llo] = [35, 32, 33, 36, 37];
        let mut run = Run::new(8192, &[LETTER, he, llo, LETTER]);
        run.stop = vec!["hello".into()];
        assert_eq!(run.ask(10, 10).unwrap(), ("h".into(), report(Finish::Stop, 10, 3)));
        // What only started as one is given at the end.
        assert_eq!(run.ask(10, 2).unwrap(), ("hhe".into(), report(Finish::Length, 10, 2)));

        // The text of an end token is not that token.
        run.model.answer = vec![less, slash, 23, more, LETTER, END];
        assert_eq!(run.ask(10, 10).unwrap(), ("</s>h".into(), report(Finish::Stop, 10, 5)));
    }

    /// A model that only continues texts writes the next turn of the user itself.
    #[test]
    fn a_transcript_ends_where_the_next_turn_starts() {
        let mut run = Run::new(8192, &[]);
        let colon = run.text.vocabulary() as u32;
        let Some(Value::Array(mut tokens)) = llama2().remove("tokenizer.ggml.tokens") else { panic!() };
        tokens.push(Value::String(":".into()));
        run.text = TextFormat::from_gguf(&with(llama2(), "ggml.tokens", Value::Array(tokens))).unwrap();

        let id = |letter: u8| u32::from(letter - b'a') + 5;
        let newline = 3;
        run.model.answer = vec![LETTER, newline, id(b'u'), id(b's'), id(b'e'), id(b'r'), colon, LETTER];
        let messages = vec![ChatMessage { role: Role::User, content: "hello".into() }];
        let prompt = run.text.render(&Input::Messages { messages }).unwrap();
        let (text, report) = run.answer(prompt, 100).unwrap();
        assert_eq!((text.as_str(), report.finish, report.completion_tokens), ("h", Finish::Stop, 7));

        // A prompt that is no conversation has no turns.
        let prompt = run.text.render(&Input::Prompt { prompt: "hello".into() }).unwrap();
        assert_eq!(run.answer(prompt, 8).unwrap().0, "h\nuser:h");
    }

    #[test]
    fn an_empty_prompt_is_the_fault_of_the_request() {
        let error = Run::new(20, &[]).ask(0, 5).unwrap_err().downcast::<JobError>().unwrap();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
    }
}
