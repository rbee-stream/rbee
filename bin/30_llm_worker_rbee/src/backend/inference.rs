//! Main inference backend implementation

use super::generate::generate;
use super::gguf::ModelFile;
use super::model::{LanguageModel, Model};
use super::text::TextFormat;
use crate::device;
use crate::engine::{Engine, Progress};
use crate::sampling::SamplingConfig;
use anyhow::{Context, Result};
use rbee_contract::{Backend, InferReport, Input};
use rbee_jobs::JobCtx;
use std::path::Path;

/// A loaded model, and how its file wants text
pub struct CandleInferenceBackend {
    model: Model,
    text: TextFormat,
}

impl CandleInferenceBackend {
    /// Load a model file for at most `max_context` tokens on device `index` of `backend`, and warm it up.
    pub fn load(path: &Path, backend: Backend, index: usize, max_context: usize, progress: &Progress) -> Result<Self> {
        let device = device::open(backend, index)?;
        let file = ModelFile::open(path, progress)?;
        let text = TextFormat::from_gguf(&file.content.metadata)?;

        let (architecture, made_for) = (file.architecture.clone(), file.context_length);
        let mut model = Model::load(file, device, max_context)?;
        tracing::info!(
            architecture,
            context = model.context(),
            made_for,
            vocabulary = text.vocabulary(),
            chat_template = text.has_template(),
            "Model loaded"
        );
        warm_up(&mut model, progress)?;
        Ok(Self { model, text })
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
        let prompt = self.text.render(&input)?;
        tracing::info!(prompt_tokens = prompt.tokens.len(), max_tokens = config.max_tokens, "Processing generation request");
        generate(&mut self.model, &self.text, prompt, config, &ctx.cancel, progress, |text| ctx.token(text))
    }
}
