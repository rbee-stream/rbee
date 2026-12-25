//! The real models of Candle on the CPU, with tiny random weights

mod common;

use candle_core::quantized::gguf_file::Value;
use candle_core::Device;
use common::{distance, logits, tokens, Experts, Tiny, VOCABULARY};
use llm_worker_rbee::backend::gguf::ModelFile;
use llm_worker_rbee::backend::model::{LanguageModel, Model};
use llm_worker_rbee::backend::CandleInferenceBackend;
use llm_worker_rbee::engine::Progress;
use llm_worker_rbee::serve;
use rbee_contract::{
    Backend, ErrorCode, Finish, InferReport, JobEvent, DEFAULT_CONTEXT, SUPPORTED_ARCHITECTURES, SUPPORTED_ROPE_SCALING,
};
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

/// Two sliding layers reach back two windows, less the token itself that both count. All layers of Phi 3 are sliding.
#[test]
fn a_sliding_layer_sees_only_its_window() {
    for architecture in ["gemma3", "phi3"] {
        // Phi 3 does not read the pattern.
        let keys =
            vec![("attention.sliding_window", Value::U32(4)), ("attention.sliding_window_pattern", Value::U32(6))];
        sees_only_its_window(&Tiny { keys, ..Tiny::new(architecture) }, 4);
    }
}

fn sees_only_its_window(tiny: &Tiny, window: usize) {
    let mut model = tiny.load(&Device::Cpu, DEFAULT_CONTEXT).unwrap();
    let last = 40;
    let reach = 2 * (window - 1);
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
        let tiny = Tiny { keys: vec![("context_length", Value::U32(100))], ..tiny };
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
        let keys = vec![("rope.freq_base", Value::F32(rope_base))];
        let tiny = Tiny { keys, lists: rope_freqs, ..Tiny::new("llama") };
        logits(&mut tiny.load(&Device::Cpu, DEFAULT_CONTEXT).unwrap(), &tokens, 512)
    };
    let factors = vec![("rope_freqs.weight", vec![1., 2., 4., 8.])];
    assert!(distance(&of(10_000., factors.clone()), &of(160_000., vec![])) < SAME);
    assert!(distance(&of(10_000., factors), &of(10_000., vec![])) > 0.01);

    let wrong = Tiny { lists: vec![("rope_freqs.weight", vec![1.; 3])], ..Tiny::new("llama") };
    assert!(wrong.load(&Device::Cpu, DEFAULT_CONTEXT).is_err());
}

/// The first logits after twelve tokens, from a script in plain Python that has nothing in common with Candle. It reads
/// the same files and follows Hugging Face's transformers 4.57.1 (the modeling files of these models, and
/// modeling_rope_utils.py), and llama.cpp for the names in a GGUF file and the order of the numbers of a head.
fn known() -> Vec<(&'static str, Tiny, [f32; 4])> {
    let float = |key, value| (key, Value::F32(value));
    let linear = |factor| [("rope.scaling.type", Value::String("linear".into())), float("rope.scaling.factor", factor)];
    // As converted from Phi-3.5-mini, but for the numbers
    let phi3 = |trained: u32, keys: &[(&'static str, Value)]| Tiny {
        keys: [
            &[
                ("context_length", Value::U32(131_072)),
                ("rope.scaling.original_context_length", Value::U32(trained)),
                ("attention.sliding_window", Value::U32(6)),
            ],
            keys,
        ]
        .concat(),
        lists: vec![
            ("rope_factors_long.weight", vec![1.5, 3., 6., 12.]),
            ("rope_factors_short.weight", vec![1., 1.25, 1.5, 2.]),
        ],
        ..Tiny::new("phi3")
    };
    let gemma3 = |window, keys: &[(&'static str, Value)]| Tiny {
        head: Some(16),
        keys: [&[("attention.sliding_window", Value::U32(window))], keys].concat(),
        tied: true,
        ..Tiny::new("gemma3")
    };
    let phi4 = Tiny { head: Some(16), keys: vec![float("rope.freq_base", 250_000.)], ..Tiny::new("phi3") };
    let llama = Tiny::new("llama");
    let longer = Tiny { keys: linear(4.).into(), ..llama.clone() };
    let longer_old = Tiny { keys: vec![float("rope.scale_linear", 4.)], ..llama.clone() };
    let llama31 = Tiny { lists: vec![("rope_freqs.weight", vec![1., 1., 3., 8.])], ..llama.clone() };
    let bases = [float("rope.freq_base", 5000.), float("rope.freq_base_swa", 300.)];
    let attention = [float("rope.scaling.attn_factor", 1.3)];
    vec![
        ("qwen2", Tiny { head: Some(16), ..Tiny::new("qwen2") }, [-1.30713, -0.03933, 0.39532, 0.87924]),
        ("gemma3-4b", gemma3(5, &linear(8.)), [0.41803, 0.32912, 0.18975, -1.09451]),
        ("gemma3-27b", Tiny { layers: 62, ..gemma3(5, &linear(8.)) }, [-0.15342, 0.95704, -0.82826, -0.52414]),
        ("gemma3-bases", gemma3(5, &bases), [0.02096, 1.03626, 0.46193, -0.88538]),
        ("gemma3-no-window", gemma3(0, &[float("final_logit_softcapping", 3.)]), [1.34891, 0.03912, 0.41120, -0.95474]),
        ("phi4", phi4, [0.18085, -0.15504, -0.02922, 0.17460]),
        ("phi3-long", phi3(4096, &[]), [0.88181, -2.00899, -2.41990, -0.04112]),
        ("phi3-short", phi3(DEFAULT_CONTEXT as u32, &[]), [0.57390, -0.82357, -2.43651, -1.18130]),
        ("phi3-attention", phi3(4096, &attention), [0.80896, -2.08040, -2.34009, 0.22743]),
        ("mistral-nemo", Tiny { head: Some(16), ..llama.clone() }, [-1.28635, 0.02062, -1.39186, 0.08734]),
        ("llama-longer", longer, [0.07330, 0.10545, -1.07423, -1.23976]),
        ("llama-longer-old", longer_old, [0.07330, 0.10545, -1.07423, -1.23976]),
        ("llama-3.1", llama31, [0.12118, 0.40557, -0.79527, -0.83857]),
        ("llama-biases", Tiny { biases: true, ..llama.clone() }, [-1.51622, 1.93291, 1.78674, 0.44566]),
        ("mixtral-old", Tiny { experts: Experts::Apart, ..llama.clone() }, [0.91772, -1.19358, -0.18472, -0.17249]),
        ("mixtral", Tiny { experts: Experts::Together, ..llama }, [0.91772, -1.19358, -0.18472, -0.17249]),
    ]
}

#[test]
fn every_kind_of_model_is_computed_as_its_file_says() {
    for (name, tiny, expected) in known() {
        let mut model = tiny.load(&Device::Cpu, DEFAULT_CONTEXT).unwrap();
        for chunk in [12, 1] {
            let found = &logits(&mut model, &tokens(12), chunk)[..4];
            assert!(distance(found, &expected) < 0.001, "{name}: {found:?} and not {expected:?}");
        }
    }
}

#[test]
fn what_a_model_can_not_compute_is_refused() {
    let refusal = |key, value: Value| {
        SUPPORTED_ARCHITECTURES.iter().map(move |architecture| {
            let tiny = Tiny { keys: vec![(key, value.clone())], ..Tiny::new(architecture) };
            format!("{:#}", tiny.load(&Device::Cpu, DEFAULT_CONTEXT).err().expect(architecture))
        })
    };
    for scaling in ["yarn", "dynamic", "su", ""] {
        for error in refusal("rope.scaling.type", Value::String(scaling.into())) {
            assert!(error.contains(&format!("rope scaling '{scaling}' is not supported")), "{error}");
        }
    }
    for error in refusal("rope.scaling.type", Value::String("longrope".into())) {
        assert!(error.contains("cannot find rope_factors_long.weight"), "{error}");
    }
    for error in refusal("rope.dimension_count", Value::U32(6)) {
        assert!(error.contains("rope for 6 of the 8 numbers of a head"), "{error}");
    }
    for error in refusal("rope.freq_base", Value::U32(6)) {
        assert!(error.contains("not a f32"), "{error}");
    }

    // What the hive lets through can be loaded.
    let factors = vec![("rope_factors_long.weight", vec![2.; 4]), ("rope_factors_short.weight", vec![1.; 4])];
    for scaling in SUPPORTED_ROPE_SCALING {
        for tiny in all() {
            let keys = vec![("rope.scaling.type", Value::String(scaling.to_string()))];
            let lists = if *scaling == "longrope" { factors.clone() } else { vec![] };
            assert!(Tiny { keys, lists, ..tiny }.load(&Device::Cpu, DEFAULT_CONTEXT).is_ok(), "{scaling}");
        }
    }
}

/// Only a file without output weights uses those of the embedding.
#[test]
fn output_weights_that_can_not_be_read_fail_the_load() {
    for tiny in all() {
        let file = tiny.write();
        let load = |change: fn(&mut ModelFile)| {
            let mut file = ModelFile::open(file.path(), &Progress::default()).unwrap();
            change(&mut file);
            Model::load(file, Device::Cpu, DEFAULT_CONTEXT)
        };
        let unreadable = |file: &mut ModelFile| {
            file.content.tensor_infos.get_mut("output.weight").unwrap().offset = 1 << 40;
        };
        assert!(load(unreadable).is_err(), "{}", tiny.architecture);
        assert!(load(|file| drop(file.content.tensor_infos.remove("output.weight"))).is_ok(), "{}", tiny.architecture);
    }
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
            "operation": "infer", "model": "org/repo", "prompt": prompt, "max_tokens": max_tokens, "seed": 8,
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
