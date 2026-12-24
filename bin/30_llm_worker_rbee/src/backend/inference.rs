//! Main inference backend implementation

use super::models::{self, Model};
use super::{chat_template, generate, tokenizer_loader};
use crate::common::SamplingConfig;
use crate::device;
use crate::engine::{Engine, Progress};
use anyhow::{Context, Result};
use candle_core::{DType, Device, Tensor};
use rbee_contract::{Backend, InferReport, Input};
use rbee_jobs::JobCtx;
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
    pub(crate) chat_template: Option<chat_template::ChatTemplate>,
}

impl CandleInferenceBackend {
    /// Load a model on device `index` of `backend` and warm it up
    pub fn load(model_path: &str, backend: Backend, index: usize, progress: &Progress) -> Result<Self> {
        let mut loaded = Self::load_on_device(model_path, device::open(backend, index)?, progress)?;
        loaded.warmup(progress)?;
        Ok(loaded)
    }

    /// Load a model (safetensors directory or .gguf file) and its tokenizer on `device`
    pub fn load_on_device(model_path: &str, device: Device, progress: &Progress) -> Result<Self> {
        let path = Path::new(model_path);
        // GGUF files carry their own (quantized) weight format
        let dtype = if model_path.ends_with(".gguf") { None } else { Some(weight_dtype(&device)?) };
        let model = models::load_model(model_path, &device, dtype, progress)?;
        let model_size_bytes = models::calculate_model_size(model_path)?;
        let tokenizer = tokenizer_loader::load_tokenizer(path)?;
        let chat_template = chat_template::ChatTemplate::find(path, &tokenizer);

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

        Ok(Self { model, tokenizer, device, eos_tokens, chat_template })
    }

    /// Run one forward pass so the first real request doesn't pay for kernel setup
    fn warmup(&mut self, progress: &Progress) -> Result<()> {
        let start = std::time::Instant::now();
        let encoding = self
            .tokenizer
            .encode("Hello", true)
            .map_err(|e| anyhow::anyhow!("Warmup tokenization failed: {e}"))?;
        let input_ids = Tensor::new(encoding.get_ids(), &self.device)?.unsqueeze(0)?;
        self.model.forward(&input_ids, 0).context("Warmup forward pass failed")?;
        progress.mark();
        tracing::info!("Warm-up complete ({} ms)", start.elapsed().as_millis());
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

impl Engine for CandleInferenceBackend {
    fn answer(
        &mut self,
        input: Input,
        config: &SamplingConfig,
        ctx: &JobCtx,
        progress: &Progress,
    ) -> Result<InferReport> {
        // A rendered chat template already contains the BOS token
        let (prompt, add_special_tokens) = match (input, &self.chat_template) {
            (Input::Messages { messages }, Some(template)) => (template.render(&messages)?, false),
            (Input::Messages { messages }, None) => (chat_template::plain_transcript(&messages), true),
            (Input::Prompt { prompt }, _) => (prompt, true),
        };
        tracing::info!(prompt_chars = prompt.len(), max_tokens = config.max_tokens, "Processing generation request");
        generate::generate(self, &prompt, add_special_tokens, config, &ctx.cancel, progress, |text| ctx.token(text))
    }
}
