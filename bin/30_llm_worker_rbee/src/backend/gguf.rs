//! The model file. It says all there is to know about a model.

use crate::engine::{Progress, ProgressReader};
use anyhow::{ensure, Context, Result};
use candle_core::quantized::gguf_file::Content;
use rbee_contract::SUPPORTED_ARCHITECTURES;
use std::fs::File;
use std::path::Path;

/// A GGUF file whose header was read
pub struct ModelFile {
    pub architecture: String,
    /// Most tokens that the model was made for
    pub context_length: usize,
    /// The metadata, and where the tensors are
    pub content: Content,
    pub reader: ProgressReader<File>,
}

impl ModelFile {
    /// Marks `progress` at each read, also at those of the tensors later.
    pub fn open(path: &Path, progress: &Progress) -> Result<Self> {
        let read = || {
            let mut reader = ProgressReader::new(File::open(path)?, progress.clone());
            let content = Content::read(&mut reader)?;
            let value = |key: &str| content.metadata.get(key).with_context(|| format!("it has no {key}"));
            let architecture = value("general.architecture")?.to_string()?.clone();
            ensure!(SUPPORTED_ARCHITECTURES.contains(&&*architecture), "unsupported architecture {architecture}");
            let context_length = value(&format!("{architecture}.context_length"))?.to_u32()? as usize;
            Ok(Self { architecture, context_length, content, reader })
        };
        read().with_context(|| format!("Could not read the model file {}", path.display()))
    }
}
