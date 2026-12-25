//! The real models of Candle on the CPU, with tiny random weights

mod common;

use candle_core::Device;
use common::{distance, logits, tokens, Tiny, VOCABULARY};
use llm_worker_rbee::backend::model::{LanguageModel, DEFAULT_CONTEXT};
use llm_worker_rbee::backend::CandleInferenceBackend;
use llm_worker_rbee::serve;
use rbee_contract::{Backend, ErrorCode, Finish, InferReport, JobEvent, SUPPORTED_ARCHITECTURES};
use rbee_jobs::{ClientError, JobClient};
use serde_json::json;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// Rounding makes this much difference
const SAME: f32 = 1e-4;

fn all() -> impl Iterator<Item = Tiny> {
    SUPPORTED_ARCHITECTURES.iter().map(|architecture| Tiny::new(architecture))
}

/// The prompt is longer than Gemma's window of 16. One token at a time needs no mask for what comes later, so it is the
/// check on the mask of the others.
#[test]
fn every_architecture_gives_the_same_logits_in_chunks() {
    let tokens = tokens(65);
    for tiny in all() {
        let mut model = tiny.load(&Device::Cpu, DEFAULT_CONTEXT).unwrap();
        let whole = logits(&mut model, &tokens, 65);
        assert_eq!(whole.len(), VOCABULARY);
        assert!(distance(&whole, &logits(&mut model, &tokens[1..], 64)) > 0.01, "{}", tiny.architecture);
        for chunk in [1, 7, 32, 64] {
            let distance = distance(&whole, &logits(&mut model, &tokens, chunk));
            assert!(distance < SAME, "{} in chunks of {chunk}: {distance}", tiny.architecture);
        }
    }
}

/// Two sliding layers reach back two windows, less the token itself that both count.
#[test]
fn a_sliding_layer_sees_only_its_window() {
    let window = 4;
    let tiny = Tiny { window, global_layer: 6, ..Tiny::new("gemma3") };
    let mut model = tiny.load(&Device::Cpu, DEFAULT_CONTEXT).unwrap();
    let last = 40;
    let reach = 2 * (window as usize - 1);
    let tokens = tokens(last + 1);
    let changed = |at: usize| {
        let mut changed = tokens.clone();
        changed[at] = (changed[at] + 1) % VOCABULARY as u32;
        changed
    };
    for chunk in [1, 5, 40, 41] {
        let usual = logits(&mut model, &tokens, chunk);
        assert!(distance(&usual, &logits(&mut model, &changed(last - reach), chunk)) > SAME, "{chunk}");
        assert!(distance(&usual, &logits(&mut model, &changed(last - reach - 1), chunk)) == 0., "{chunk}");
    }
}

#[test]
fn the_context_is_the_smaller_of_what_was_asked_for_and_the_file() {
    for tiny in all() {
        let tiny = Tiny { context_length: 100, ..tiny };
        for (asked, context) in [(64, 64), (100, 100), (DEFAULT_CONTEXT, 100)] {
            let mut model = tiny.load(&Device::Cpu, asked).unwrap();
            assert_eq!(model.context(), context);
            logits(&mut model, &tokens(context), 30);
            assert!(model.forward(&[1], context).is_err());
        }
    }
}

/// 512 tokens of a large model take a CPU longer than the hive waits for a step.
#[test]
fn a_cpu_gets_few_tokens_at_once() {
    for tiny in all() {
        assert_eq!(tiny.load(&Device::Cpu, DEFAULT_CONTEXT).unwrap().chunk(), 16);
    }
}

/// Only how far tokens are apart counts, so the same ones give the same further on. One at a time they need none before.
#[test]
fn llama_goes_on_after_4096_tokens() {
    let mut model = Tiny::new("llama").load(&Device::Cpu, DEFAULT_CONTEXT).unwrap();
    let mut from = |start: usize, step: usize| {
        model.reset();
        let mut last = Vec::new();
        for (index, token) in tokens(10).into_iter().enumerate() {
            last = model.forward(&[token], start + index * step).unwrap().to_vec1().unwrap();
        }
        last
    };
    for start in [4090, 8000] {
        assert!(distance(&from(0, 1), &from(start, 1)) < 0.001, "{start}");
        assert!(distance(&from(0, 1), &from(start, 2)) > 0.01, "{start}");
    }
}

/// The factors 1, 2, 4 and 8 make of the frequencies 1 / 10000^(i/4) those of 1 / 160000^(i/4), because 16^(1/4) is 2.
#[test]
fn the_factors_of_a_llama_file_divide_its_frequencies() {
    let tokens = tokens(50);
    let of = |rope_base, rope_freqs| {
        let tiny = Tiny { rope_base, rope_freqs, ..Tiny::new("llama") };
        logits(&mut tiny.load(&Device::Cpu, DEFAULT_CONTEXT).unwrap(), &tokens, 512)
    };
    let factors = Some(vec![1., 2., 4., 8.]);
    assert!(distance(&of(10_000., factors.clone()), &of(160_000., None)) < SAME);
    assert!(distance(&of(10_000., factors), &of(10_000., None)) > 0.01);

    let wrong = Tiny { rope_freqs: Some(vec![1.; 3]), ..Tiny::new("llama") };
    assert!(wrong.load(&Device::Cpu, DEFAULT_CONTEXT).is_err());
}

#[test]
fn another_architecture_is_named() {
    for name in ["gemma2", "mistral", "deepseek2"] {
        let error = Tiny::new(name).load(&Device::Cpu, DEFAULT_CONTEXT).err().unwrap();
        assert!(format!("{error:#}").contains(&format!("unsupported architecture {name}")), "{error:#}");
    }
}

struct Worker {
    client: JobClient,
    stopping: CancellationToken,
}

impl Worker {
    /// The whole worker with the model file of `tiny`
    async fn start(tiny: &Tiny, context: usize) -> Self {
        let file = tiny.write();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = JobClient {
            http: JobClient::http(),
            base_url: format!("http://{}", listener.local_addr().unwrap()),
            token: None,
            name: "worker".into(),
            update: "update".into(),
            version: "test",
        };
        let load = move |progress: &_| CandleInferenceBackend::load(file.path(), Backend::Cpu, 0, context, progress);
        let stopping = CancellationToken::new();
        tokio::spawn(serve(listener, "org/repo:file.gguf".into(), String::new(), load, stopping.clone()));
        let health = format!("{}/health", client.base_url);
        let ready = async {
            while client.http.get(&health).send().await.unwrap().status() != 200 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(20), ready).await.expect("not ready");
        Self { client, stopping }
    }

    async fn ask(&self, prompt: &str, max_tokens: u32) -> (String, Result<InferReport, ClientError>) {
        let request = json!({
            "operation": "infer", "model": "org/repo", "prompt": prompt, "max_tokens": max_tokens, "seed": 5,
        });
        let mut text = String::new();
        let read = |event| {
            if let JobEvent::Token { text: token } = event {
                text.push_str(&token);
            }
        };
        let end = self.client.start(&request).await.unwrap().finish(read).await;
        (text, end)
    }
}

#[tokio::test]
async fn a_worker_answers_with_each_architecture_and_the_same_again() {
    for tiny in all() {
        let worker = Worker::start(&tiny, DEFAULT_CONTEXT).await;
        let prompt = "abc xyz. ".repeat(60);
        let (text, end) = worker.ask(&prompt, 20).await;
        assert!(!text.is_empty(), "{}", tiny.architecture);
        let report = end.as_ref().unwrap();
        assert!(report.prompt_tokens > 512 && report.completion_tokens > 1, "{report:?}");
        worker.ask("another", 5).await.1.unwrap();
        assert_eq!(worker.ask(&prompt, 20).await, (text, end), "{}", tiny.architecture);
        worker.stopping.cancel();
    }
}

#[tokio::test]
async fn a_prompt_longer_than_the_context_is_the_fault_of_the_request() {
    let worker = Worker::start(&Tiny::new("llama"), 20).await;
    let Err(ClientError::Failed(error)) = worker.ask(&"a".repeat(30), 5).await.1 else { panic!("no error") };
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    // With the first token and the space before the text
    assert!(error.message.contains("32 tokens") && error.message.contains("at most 19"), "{error}");

    let report = worker.ask(&"a".repeat(17), 500).await.1.unwrap();
    assert_eq!(report, InferReport { finish: Finish::Length, prompt_tokens: 19, completion_tokens: 1 });
    worker.stopping.cancel();
}
