//! Writes models of a few kilobytes with random weights, as GGUF files that the worker loads like any other

use candle_core::quantized::gguf_file::{self, Value};
use candle_core::quantized::{GgmlDType, QTensor};
use candle_core::{Device, Tensor};
use llm_worker_rbee::backend::gguf::ModelFile;
use llm_worker_rbee::backend::model::Model;
use llm_worker_rbee::engine::Progress;
use std::collections::BTreeMap;
use std::fs::File;
use tempfile::NamedTempFile;

pub const LAYERS: usize = 2;
const HEADS: usize = 4;
const KV_HEADS: usize = 2;
const EXPERTS: usize = 4;
/// Tokens of the vocabulary
pub const VOCABULARY: usize = 32;

/// How to write a model
#[derive(Clone)]
pub struct Tiny {
    pub architecture: &'static str,
    pub layers: usize,
    /// Size of an embedding. Quantized weights need a multiple of 256.
    pub width: usize,
    /// Size of an attention head, when it is not that of an embedding divided by the heads
    pub head: Option<usize>,
    pub weights: GgmlDType,
    /// Metadata of the architecture beside or in place of the usual
    pub keys: Vec<(&'static str, Value)>,
    /// More tensors, as the factors of rope
    pub lists: Vec<(&'static str, Vec<f32>)>,
    /// It has no weights for the output layer.
    pub tied: bool,
    /// llama: every layer adds a bias.
    pub biases: bool,
    pub experts: Experts,
}

/// llama: a mixture of four experts, of which two answer for each token
#[derive(Clone, Copy, PartialEq)]
#[allow(dead_code)] // only models.rs has some
pub enum Experts {
    None,
    /// With tensors of their own
    Apart,
    /// With one tensor for all, as in newer files
    Together,
}

impl Tiny {
    pub fn new(architecture: &'static str) -> Self {
        Self {
            architecture,
            layers: LAYERS,
            width: 32,
            head: None,
            weights: GgmlDType::F32,
            keys: Vec::new(),
            lists: Vec::new(),
            tied: false,
            biases: false,
            experts: Experts::None,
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
        self.head.unwrap_or(self.width / HEADS)
    }

    fn metadata(&self) -> BTreeMap<String, Value> {
        let number = |number: usize| Value::U32(number as u32);
        let of_model = [
            ("context_length", number(8192)),
            ("block_count", number(self.layers)),
            ("embedding_length", number(self.width)),
            ("feed_forward_length", number(self.width)),
            ("attention.head_count", number(HEADS)),
            ("attention.head_count_kv", number(KV_HEADS)),
            ("attention.key_length", number(self.head())),
            ("attention.value_length", number(self.head())),
            ("attention.layer_norm_rms_epsilon", Value::F32(1e-6)),
        ];
        let of_gemma = [("attention.sliding_window", number(16)), ("attention.sliding_window_pattern", number(2))];
        let of_experts = [("expert_count", number(EXPERTS)), ("expert_used_count", number(2))];
        let mut metadata = BTreeMap::from([("general.architecture".into(), Value::String(self.architecture.into()))]);
        let of_model = of_model
            .into_iter()
            .chain(of_gemma.into_iter().filter(|_| self.architecture == "gemma3"))
            .chain(of_experts.into_iter().filter(|_| self.experts != Experts::None))
            .chain(self.keys.clone());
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
        let (width, all, kv) = (self.width, HEADS * self.head(), KV_HEADS * self.head());
        let mut random = Random(7);
        let mut tensors = Vec::new();
        // Several of the same size become one tensor.
        let mut matrices = |name: String, count: usize, rows: usize, columns: usize| {
            let values = (0..count * rows * columns).map(|_| random.next() * 2. / (columns as f32).sqrt()).collect();
            let matrices = Tensor::from_vec(values, (count, rows, columns), &Device::Cpu).unwrap();
            let matrices = if count == 1 { matrices.squeeze(0).unwrap() } else { matrices };
            tensors.push((name, QTensor::quantize(&matrices, self.weights).unwrap()));
        };
        matrices("token_embd.weight".into(), 1, VOCABULARY, width);
        if !self.tied {
            matrices("output.weight".into(), 1, VOCABULARY, width);
        }
        for layer in 0..self.layers {
            let mut matrix = |name: &str, rows, columns| {
                matrices(format!("blk.{layer}.{name}.weight"), 1, rows, columns);
            };
            matrix("attn_output", width, all);
            if self.architecture == "phi3" {
                matrix("attn_qkv", all + 2 * kv, width);
                // The gate is in it too
                matrix("ffn_up", 2 * width, width);
                matrix("ffn_down", width, width);
                continue;
            }
            matrix("attn_q", all, width);
            matrix("attn_k", kv, width);
            matrix("attn_v", kv, width);
            if self.experts != Experts::None {
                matrix("ffn_gate_inp", EXPERTS, width);
            }
            for name in ["ffn_gate", "ffn_down", "ffn_up"] {
                match self.experts {
                    Experts::None => matrices(format!("blk.{layer}.{name}.weight"), 1, width, width),
                    Experts::Apart => (0..EXPERTS)
                        .for_each(|expert| matrices(format!("blk.{layer}.{name}.{expert}.weight"), 1, width, width)),
                    Experts::Together => matrices(format!("blk.{layer}.{name}_exps.weight"), EXPERTS, width, width),
                }
            }
        }

        let mut vector = |name: String, values: Vec<f32>| {
            let vector = Tensor::new(values, &Device::Cpu).unwrap();
            tensors.push((name, QTensor::quantize(&vector, GgmlDType::F32).unwrap()));
        };
        vector("output_norm.weight".into(), vec![1.; width]);
        for layer in 0..self.layers {
            let mut vector = |name: &str, values| vector(format!("blk.{layer}.{name}"), values);
            vector("attn_norm.weight", vec![1.; width]);
            vector("ffn_norm.weight", vec![1.; width]);
            if self.architecture == "qwen2" || self.biases {
                vector("attn_q.bias", vec![0.1; all]);
                vector("attn_k.bias", vec![0.2; kv]);
                vector("attn_v.bias", vec![0.3; kv]);
            }
            if self.biases {
                vector("attn_output.bias", vec![0.4; width]);
                vector("ffn_gate.bias", vec![0.5; width]);
                vector("ffn_down.bias", vec![0.6; width]);
                vector("ffn_up.bias", vec![0.7; width]);
            }
            if self.architecture == "gemma3" {
                vector("attn_q_norm.weight", vec![1.; self.head()]);
                vector("attn_k_norm.weight", vec![1.; self.head()]);
                vector("post_attention_norm.weight", vec![1.; width]);
                vector("post_ffw_norm.weight", vec![1.; width]);
            }
        }
        for (name, values) in &self.lists {
            vector(name.to_string(), values.clone());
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
