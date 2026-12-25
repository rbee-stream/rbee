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

#[cfg(test)]
mod tests {
    use super::*;
    use rbee_contract::SUPPORTED_TENSOR_TYPES;

    #[test]
    fn candle_reads_the_types_of_the_contract_and_no_others() {
        let reads = |kind: u32| {
            // Version 3, one tensor and no metadata; the tensor "t" with one size, its type and its place
            let start = [&b"GGUF"[..], &3u32.to_le_bytes(), &1u64.to_le_bytes(), &0u64.to_le_bytes()].concat();
            let tensor = [&1u64.to_le_bytes()[..], b"t", &1u32.to_le_bytes(), &256u64.to_le_bytes()].concat();
            let file = [&start[..], &tensor, &kind.to_le_bytes(), &0u64.to_le_bytes()].concat();
            Content::read(&mut std::io::Cursor::new(file)).ok()
        };
        let read: Vec<(u32, String)> = (0..1000)
            .filter_map(|kind| Some((kind, format!("{:?}", reads(kind)?.tensor_infos["t"].ggml_dtype))))
            .collect();
        // Candle writes Q4K for Q4_K.
        let plain = |name: &str| name.replace('_', "");
        let known: Vec<_> = SUPPORTED_TENSOR_TYPES.iter().map(|(kind, name)| (*kind, plain(name))).collect();
        assert_eq!(read.iter().map(|(kind, name)| (*kind, plain(name))).collect::<Vec<_>>(), known);
    }
}
