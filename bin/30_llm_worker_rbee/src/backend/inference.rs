//! Main inference backend implementation

use super::generate::{self, Finish};
use super::models::{self, Model};
use super::tokenizer_loader;
use crate::common::{InferenceResult, SamplingConfig, StopReason};
use crate::http::InferenceBackend;
use crate::narration::{ACTION_MODEL_LOAD, ACTION_WARMUP};
use anyhow::{Context, Result};
use async_trait::async_trait;
use candle_core::{DType, Device, Tensor};
use observability_narration_core::n;
use std::path::Path;
use tokenizers::Tokenizer;

/// End-of-turn tokens used by common chat models. Any of these that exist in the
/// tokenizer's vocabulary end generation, in addition to the model's configured EOS.
const EOS_TOKEN_NAMES: &[&str] = &[
    "</s>",
    "<|endoftext|>",
    "<|end_of_text|>",
    "<|eot_id|>",
    "<|im_end|>",
    "<|end|>",
    "<end_of_turn>",
    "<｜end▁of▁sentence｜>",
];

/// A loaded model plus its tokenizer, on one device
pub struct CandleInferenceBackend {
    pub(crate) model: Model,
    pub(crate) tokenizer: Tokenizer,
    pub(crate) device: Device,
    /// Token ids that end generation
    pub(crate) eos_tokens: Vec<u32>,
    /// Chat template from the model files, if any (Jinja, as in tokenizer_config.json)
    pub(crate) chat_template: Option<super::chat_template::ChatTemplate>,
    model_size_bytes: u64,
}

impl CandleInferenceBackend {
    /// Load a model on the CPU
    #[cfg(feature = "cpu")]
    pub fn load(model_path: &str) -> Result<Self> {
        Self::load_on_device(model_path, Device::Cpu)
    }

    /// Load a model on a CUDA GPU
    #[cfg(feature = "cuda")]
    pub fn load(model_path: &str, gpu_id: usize) -> Result<Self> {
        Self::load_on_device(model_path, Device::new_cuda(gpu_id)?)
    }

    /// Load a model on a Metal GPU
    #[cfg(feature = "metal")]
    pub fn load(model_path: &str, gpu_id: usize) -> Result<Self> {
        Self::load_on_device(model_path, Device::new_metal(gpu_id)?)
    }

    /// Load a model on a ROCm GPU
    #[cfg(feature = "rocm")]
    pub fn load(model_path: &str, gpu_id: usize) -> Result<Self> {
        Self::load_on_device(model_path, Device::new_rocm(gpu_id)?)
    }

    /// Load a model (safetensors directory or .gguf file) and its tokenizer on `device`
    pub fn load_on_device(model_path: &str, device: Device) -> Result<Self> {
        let path = Path::new(model_path);
        // GGUF files carry their own (quantized) weight format
        let dtype = if model_path.ends_with(".gguf") { None } else { Some(weight_dtype(&device)?) };
        let model = models::load_model(model_path, &device, dtype)?;
        let model_size_bytes = models::calculate_model_size(model_path)?;
        let tokenizer = tokenizer_loader::load_tokenizer(path)?;
        let chat_template = super::chat_template::ChatTemplate::find(path, &tokenizer);

        let mut eos_tokens = model.eos_tokens().ids();
        for name in EOS_TOKEN_NAMES {
            if let Some(id) = tokenizer.token_to_id(name) {
                if !eos_tokens.contains(&id) {
                    eos_tokens.push(id);
                }
            }
        }

        tracing::info!(
            architecture = model.architecture(),
            dtype = ?dtype,
            vocab_size = model.vocab_size(),
            tokenizer_vocab = tokenizer.get_vocab_size(true),
            model_size_mb = model_size_bytes / 1_000_000,
            eos_tokens = ?eos_tokens,
            chat_template = chat_template.is_some(),
            "Model and tokenizer loaded"
        );
        n!(
            ACTION_MODEL_LOAD,
            "Loaded {} model ({} MB, vocab: {})",
            model.architecture(),
            model_size_bytes / 1_000_000,
            model.vocab_size()
        );

        Ok(Self { model, tokenizer, device, eos_tokens, chat_template, model_size_bytes })
    }

    /// Approximate memory used by the weights
    pub fn memory_bytes(&self) -> u64 {
        self.model_size_bytes
    }

    /// Run one forward pass so the first real request doesn't pay for kernel setup
    pub fn warmup(&mut self) -> Result<()> {
        n!(ACTION_WARMUP, "Starting GPU warmup");
        let start = std::time::Instant::now();
        let encoding = self
            .tokenizer
            .encode("Hello", true)
            .map_err(|e| anyhow::anyhow!("Warmup tokenization failed: {e}"))?;
        let input_ids = Tensor::new(encoding.get_ids(), &self.device)?.unsqueeze(0)?;
        self.model.forward(&input_ids, 0).context("Warmup forward pass failed")?;
        n!(ACTION_WARMUP, "GPU warmup complete ({} ms)", start.elapsed().as_millis());
        Ok(())
    }
}

/// dtype for safetensors weights: BF16 on CUDA, F32 elsewhere.
///
/// Metal and ROCm stay on F32 until half precision is verified there. Override with
/// `RBEE_DTYPE=f32|f16|bf16`. GGUF models ignore this and use their quantized format.
fn weight_dtype(device: &Device) -> Result<DType> {
    if let Ok(value) = std::env::var("RBEE_DTYPE") {
        return match value.to_ascii_lowercase().as_str() {
            "f32" => Ok(DType::F32),
            "f16" => Ok(DType::F16),
            "bf16" => Ok(DType::BF16),
            other => anyhow::bail!("RBEE_DTYPE must be f32, f16 or bf16, got '{other}'"),
        };
    }
    Ok(if device.is_cuda() { DType::BF16 } else { DType::F32 })
}

#[async_trait]
impl InferenceBackend for CandleInferenceBackend {
    async fn execute(
        &mut self,
        prompt: &str,
        config: &SamplingConfig,
    ) -> Result<InferenceResult, Box<dyn std::error::Error + Send + Sync>> {
        let start = std::time::Instant::now();
        let mut pieces = Vec::new();
        let finish = generate::generate(self, prompt, true, config, |text| {
            pieces.push(text);
            true
        })?;
        let decode_time_ms = start.elapsed().as_millis() as u64;

        let stop_reason = match finish {
            Finish::Eos => StopReason::Eos,
            Finish::Stop => StopReason::StopSequence,
            Finish::Length => StopReason::MaxTokens,
            Finish::Cancelled => StopReason::Cancelled,
        };
        let mut result = InferenceResult::max_tokens(pieces, Vec::new(), config.seed, decode_time_ms);
        result.stop_reason = stop_reason;
        Ok(result)
    }

    async fn cancel(&self, _job_id: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        Ok(())
    }

    fn vram_usage(&self) -> u64 {
        if self.device.is_cpu() {
            0
        } else {
            self.model_size_bytes
        }
    }

    fn is_healthy(&self) -> bool {
        true
    }
}
