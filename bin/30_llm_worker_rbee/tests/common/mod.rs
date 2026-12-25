//! Writes models of a few kilobytes with random weights, as GGUF files that the worker loads like any other

use candle_core::quantized::gguf_file::{self, Value};
use candle_core::quantized::{GgmlDType, QTensor};
use candle_core::{Device, Tensor};
use llm_worker_rbee::backend::gguf::ModelFile;
use llm_worker_rbee::backend::model::Model;
use llm_worker_rbee::engine::Progress;
use std::fs::File;
use tempfile::NamedTempFile;

pub const LAYERS: usize = 2;
const HEADS: usize = 4;
const KV_HEADS: usize = 2;
/// Tokens of the vocabulary
pub const VOCABULARY: usize = 32;

/// How to write a model
#[derive(Clone)]
pub struct Tiny {
    pub architecture: &'static str,
    /// Size of an embedding. Quantized weights need a multiple of 256.
    pub width: usize,
    pub weights: GgmlDType,
    pub context_length: u32,
    pub rope_base: f32,
    pub rope_freqs: Option<Vec<f32>>,
    /// Gemma 3: tokens that a sliding layer sees, and which layer is not a sliding one
    pub window: u32,
    pub global_layer: u32,
}

impl Tiny {
    pub fn new(architecture: &'static str) -> Self {
        Self {
            architecture,
            width: 32,
            weights: GgmlDType::F32,
            context_length: 8192,
            rope_base: 10_000.,
            rope_freqs: None,
            window: 16,
            global_layer: 2,
        }
    }

    pub fn write(&self) -> NamedTempFile {
        let file = tempfile::Builder::new().suffix(".gguf").tempfile().unwrap();
        let tensors = self.tensors();
        let tensors: Vec<_> = tensors.iter().map(|(name, tensor)| (name.as_str(), tensor)).collect();
        let metadata = self.metadata();
        let metadata: Vec<_> = metadata.iter().map(|(name, value)| (name.as_str(), value)).collect();
        gguf_file::write(&mut File::create(file.path()).unwrap(), &metadata, &tensors).unwrap();
        file
    }

    /// The model on `device`, for at most `max_context` tokens
    pub fn load(&self, device: &Device, max_context: usize) -> anyhow::Result<Model> {
        let file = self.write();
        Model::load(ModelFile::open(file.path(), &Progress::default())?, device.clone(), max_context)
    }

    fn head(&self) -> usize {
        self.width / HEADS
    }

    fn metadata(&self) -> Vec<(String, Value)> {
        let number = |number: usize| Value::U32(number as u32);
        let mut metadata = vec![("general.architecture".to_string(), Value::String(self.architecture.into()))];
        let of_model = [
            ("context_length", Value::U32(self.context_length)),
            ("block_count", number(LAYERS)),
            ("embedding_length", number(self.width)),
            ("feed_forward_length", number(self.width)),
            ("attention.head_count", number(HEADS)),
            ("attention.head_count_kv", number(KV_HEADS)),
            ("attention.key_length", number(self.head())),
            ("attention.value_length", number(self.head())),
            ("attention.layer_norm_rms_epsilon", Value::F32(1e-6)),
            ("attention.sliding_window", Value::U32(self.window)),
            ("attention.sliding_window_type", Value::U32(self.global_layer)),
            ("rope.dimension_count", number(self.head())),
            ("rope.freq_base", Value::F32(self.rope_base)),
        ];
        metadata.extend(of_model.map(|(name, value)| (format!("{}.{name}", self.architecture), value)));

        let letters = ('a'..='z').map(String::from);
        let tokens: Vec<_> =
            ["<unk>", "<s>", "</s>", "▁", ".", ","].map(String::from).into_iter().chain(letters).collect();
        assert_eq!(tokens.len(), VOCABULARY);
        let types = (0..VOCABULARY).map(|id| Value::I32(if id < 3 { 3 } else { 1 })).collect();
        let of_tokenizer = [
            ("model", Value::String("llama".into())),
            ("tokens", Value::Array(tokens.into_iter().map(Value::String).collect())),
            ("scores", Value::Array(vec![Value::F32(0.); VOCABULARY])),
            ("token_type", Value::Array(types)),
            ("bos_token_id", Value::U32(1)),
            ("eos_token_id", Value::U32(2)),
        ];
        metadata.extend(of_tokenizer.map(|(name, value)| (format!("tokenizer.ggml.{name}"), value)));
        metadata
    }

    fn tensors(&self) -> Vec<(String, QTensor)> {
        let (width, kv) = (self.width, KV_HEADS * self.head());
        let mut random = Random(7);
        let mut tensors = Vec::new();
        let mut matrix = |name: String, rows: usize, columns: usize| {
            let values = (0..rows * columns).map(|_| random.next() * 2. / (columns as f32).sqrt()).collect();
            let matrix = Tensor::from_vec(values, (rows, columns), &Device::Cpu).unwrap();
            tensors.push((name, QTensor::quantize(&matrix, self.weights).unwrap()));
        };
        matrix("token_embd.weight".into(), VOCABULARY, width);
        matrix("output.weight".into(), VOCABULARY, width);
        for layer in 0..LAYERS {
            let mut matrix = |name: &str, rows, columns| matrix(format!("blk.{layer}.{name}.weight"), rows, columns);
            matrix("attn_output", width, width);
            matrix("ffn_down", width, width);
            if self.architecture == "phi3" {
                matrix("attn_qkv", width + 2 * kv, width);
                // The gate is in it too
                matrix("ffn_up", 2 * width, width);
            } else {
                matrix("attn_q", width, width);
                matrix("attn_k", kv, width);
                matrix("attn_v", kv, width);
                matrix("ffn_gate", width, width);
                matrix("ffn_up", width, width);
            }
        }

        let mut vector = |name: String, values: Vec<f32>| {
            let vector = Tensor::new(values, &Device::Cpu).unwrap();
            tensors.push((name, QTensor::quantize(&vector, GgmlDType::F32).unwrap()));
        };
        vector("output_norm.weight".into(), vec![1.; width]);
        for layer in 0..LAYERS {
            let mut vector = |name: &str, values| vector(format!("blk.{layer}.{name}"), values);
            vector("attn_norm.weight", vec![1.; width]);
            vector("ffn_norm.weight", vec![1.; width]);
            match self.architecture {
                "qwen2" => {
                    vector("attn_q.bias", vec![0.1; width]);
                    vector("attn_k.bias", vec![0.2; kv]);
                    vector("attn_v.bias", vec![0.3; kv]);
                }
                "gemma3" => {
                    vector("attn_q_norm.weight", vec![1.; self.head()]);
                    vector("attn_k_norm.weight", vec![1.; self.head()]);
                    vector("post_attention_norm.weight", vec![1.; width]);
                    vector("post_ffw_norm.weight", vec![1.; width]);
                }
                _ => {}
            }
        }
        if let Some(factors) = &self.rope_freqs {
            vector("rope_freqs.weight".into(), factors.clone());
        }
        tensors
    }
}

/// The same numbers at each run, from -1 to 1
struct Random(u32);

impl Random {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2. - 1.
    }
}

/// `length` tokens without a pattern
pub fn tokens(length: usize) -> Vec<u32> {
    let mut random = Random(11);
    (0..length).map(|_| ((random.next() + 1.) * 1000.) as u32 % VOCABULARY as u32).collect()
}

/// The logits after the last token, when at most `chunk` go through the model at once
pub fn logits(model: &mut Model, tokens: &[u32], chunk: usize) -> Vec<f32> {
    use llm_worker_rbee::backend::model::LanguageModel;
    model.reset();
    let mut logits = None;
    for (index, part) in tokens.chunks(chunk).enumerate() {
        logits = Some(model.forward(part, index * chunk).unwrap());
    }
    logits.unwrap().to_vec1().unwrap()
}

/// The largest difference between two lists
#[allow(dead_code)] // memory.rs compares nothing
pub fn distance(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0., |max, now| if now.is_nan() { f32::NAN } else { now.max(max) })
}
