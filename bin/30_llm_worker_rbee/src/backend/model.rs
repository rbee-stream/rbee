//! The models that Candle can run

use super::gguf::ModelFile;
use anyhow::{bail, Context, Result};
use candle_core::{DType, Device, Tensor};
use candle_transformers::models::{quantized_gemma3, quantized_llama, quantized_phi3, quantized_qwen2};

/// Most tokens of a prompt and its answer together, unless the user asks for another number. Memory grows with it.
pub const DEFAULT_CONTEXT: usize = 8192;

/// What an answer needs of a model
pub trait LanguageModel {
    /// Most tokens of a prompt and its answer together
    fn context(&self) -> usize;

    /// Most tokens to compute at once. A cancel and the progress wait for all of them, and the attention of a layer
    /// takes memory for each of them times all tokens before it.
    fn chunk(&self) -> usize;

    /// Compute `tokens`, which come after the `position` ones that it has. Gives the logits after the last one, and
    /// returns when the device is done.
    fn forward(&mut self, tokens: &[u32], position: usize) -> Result<Tensor>;

    /// Forget all tokens and free their memory.
    fn reset(&mut self);
}

enum Weights {
    Llama(quantized_llama::ModelWeights),
    Qwen2(quantized_qwen2::ModelWeights),
    Phi3(quantized_phi3::ModelWeights),
    Gemma3(quantized_gemma3::ModelWeights),
}

/// A model on its device
pub struct Model {
    weights: Weights,
    device: Device,
    context: usize,
}

impl Model {
    /// Load the model for at most `max_context` tokens, or fewer when it was made for fewer.
    pub fn load(file: ModelFile, device: Device, max_context: usize) -> Result<Self> {
        let ModelFile { architecture, context_length, content, mut reader } = file;
        let context = context_length.min(max_context);
        let reader = &mut reader;
        let weights = match architecture.as_str() {
            "llama" => quantized_llama::ModelWeights::from_gguf(content, reader, &device, context).map(Weights::Llama),
            "qwen2" => quantized_qwen2::ModelWeights::from_gguf(content, reader, &device, context).map(Weights::Qwen2),
            "phi3" => {
                quantized_phi3::ModelWeights::from_gguf(false, content, reader, &device, context).map(Weights::Phi3)
            }
            "gemma3" => {
                quantized_gemma3::ModelWeights::from_gguf(content, reader, &device, context).map(Weights::Gemma3)
            }
            other => bail!("unsupported architecture {other}"),
        };
        let weights = weights.with_context(|| format!("Could not load the {architecture} model"))?;
        Ok(Self { weights, device, context })
    }
}

impl LanguageModel for Model {
    fn context(&self) -> usize {
        self.context
    }

    fn chunk(&self) -> usize {
        // A CPU computes the tokens one after the other, so more at once are not faster. 512 can take it minutes, and
        // the hive takes a worker without progress for stuck.
        if self.device.is_cpu() {
            16
        } else {
            512
        }
    }

    fn forward(&mut self, tokens: &[u32], position: usize) -> Result<Tensor> {
        let input = Tensor::new(tokens, &self.device)?.unsqueeze(0)?;
        let logits = match &mut self.weights {
            Weights::Llama(model) => model.forward(&input, position),
            Weights::Qwen2(model) => model.forward(&input, position),
            Weights::Phi3(model) => model.forward(&input, position),
            Weights::Gemma3(model) => model.forward(&input, position),
        }?;
        // A GPU only queues the work, and then neither a cancel nor the progress would mean anything.
        self.device.synchronize()?;
        Ok(logits.squeeze(0)?.to_dtype(DType::F32)?)
    }

    fn reset(&mut self) {
        match &mut self.weights {
            Weights::Llama(model) => model.clear_kv_cache(),
            Weights::Qwen2(model) => model.clear_kv_cache(),
            Weights::Phi3(model) => model.clear_kv_cache(),
            Weights::Gemma3(model) => model.clear_kv_cache(),
        }
    }
}
