//! Main inference backend implementation

use super::chat_template::{plain_transcript, ChatTemplate};
use super::generate;
use super::gguf::ModelFile;
use super::gguf_tokenizer::tokenizer_from_metadata;
use super::model::{LanguageModel, Model};
use crate::common::SamplingConfig;
use crate::device;
use crate::engine::{Engine, Progress};
use anyhow::{Context, Result};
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

/// A loaded model plus its tokenizer
pub struct CandleInferenceBackend<M = Model> {
    pub(crate) model: M,
    pub(crate) tokenizer: Tokenizer,
    /// Token ids that end generation
    pub(crate) eos_tokens: Vec<u32>,
    /// Chat template of the model file, if it has one (Jinja)
    pub(crate) chat_template: Option<ChatTemplate>,
}

impl CandleInferenceBackend {
    /// Load a model file for at most `max_context` tokens on device `index` of `backend`, and warm it up.
    pub fn load(path: &Path, backend: Backend, index: usize, max_context: usize, progress: &Progress) -> Result<Self> {
        let device = device::open(backend, index)?;
        let file = ModelFile::open(path, progress)?;
        let metadata = &file.content.metadata;
        let tokenizer = tokenizer_from_metadata(metadata).context("Could not read the tokenizer of the model file")?;
        let chat_template = ChatTemplate::from_metadata(metadata, &tokenizer);

        let configured = metadata.get("tokenizer.ggml.eos_token_id").and_then(|id| id.to_u32().ok());
        let mut eos_tokens = Vec::from_iter(configured);
        eos_tokens.extend(EOS_TOKEN_NAMES.iter().filter_map(|name| tokenizer.token_to_id(name)));

        let (architecture, made_for) = (file.architecture.clone(), file.context_length);
        let mut model = Model::load(file, device, max_context)?;
        tracing::info!(
            architecture,
            context = model.context(),
            made_for,
            vocabulary = tokenizer.get_vocab_size(true),
            ?eos_tokens,
            chat_template = chat_template.is_some(),
            "Model loaded"
        );
        warm_up(&mut model, progress)?;
        Ok(Self { model, tokenizer, eos_tokens, chat_template })
    }
}

/// Run one forward pass, so that the first request does not pay for the set-up of the kernels.
fn warm_up(model: &mut Model, progress: &Progress) -> Result<()> {
    let start = std::time::Instant::now();
    model.forward(&[0, 0], 0).context("Warmup forward pass failed")?;
    model.reset();
    progress.mark();
    tracing::info!("Warm-up complete ({} ms)", start.elapsed().as_millis());
    Ok(())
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
            (Input::Messages { messages }, None) => (plain_transcript(&messages), true),
            (Input::Prompt { prompt }, _) => (prompt, true),
        };
        tracing::info!(prompt_chars = prompt.len(), max_tokens = config.max_tokens, "Processing generation request");
        generate::generate(self, &prompt, add_special_tokens, config, &ctx.cancel, progress, |text| ctx.token(text))
    }
}
