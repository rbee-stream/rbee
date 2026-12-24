//! Quantized Qwen model loader
//!
//! Created by:
//! Refactored by: (split into components/loader, now uses helper functions)

use anyhow::{Context, Result};
use candle_core::Device;
use candle_transformers::models::quantized_qwen2::ModelWeights;
use std::path::Path;

use super::QuantizedQwenModel;
use crate::backend::models::helpers::{extract_eos_token_id, extract_vocab_size, load_gguf_content};
use crate::engine::Progress;

impl QuantizedQwenModel {
    /// Load quantized Qwen model from GGUF file
    ///
    /// Loads GGUF files using candle's quantized model support
    /// Dtype parameter is ignored - GGUF files have fixed quantization format
    ///
    /// # Arguments
    /// * `dtype` - Ignored for GGUF files (quantization format is in file metadata)
    pub fn load(
        path: &Path,
        device: &Device,
        dtype: Option<candle_core::DType>,
        progress: &Progress,
    ) -> Result<Self> {
        // Validate dtype parameter - warn if user tries to override GGUF format
        if let Some(requested_dtype) = dtype {
            tracing::warn!(
                requested_dtype = ?requested_dtype,
                "dtype parameter ignored for GGUF files - quantization format is fixed in file metadata"
            );
        }
        tracing::info!(path = ?path, "Loading GGUF Qwen model");

        tracing::info!("Loading GGUF Qwen model from {}", path.display());

        // Use helper functions
        let (mut file, content) = load_gguf_content(path, progress)?;
        let vocab_size = extract_vocab_size(&content, "qwen")?;
        let eos_token_id = extract_eos_token_id(&content, 151643);

        tracing::info!(
            vocab_size = vocab_size,
            eos_token_id = eos_token_id,
            tensors = content.tensor_infos.len(),
            "GGUF Qwen metadata loaded"
        );

        let model = ModelWeights::from_gguf(content, &mut file, device)
            .with_context(|| "Failed to load Qwen model weights from GGUF")?;

        tracing::info!("GGUF Qwen model loaded (vocab={}, eos={})", vocab_size, eos_token_id);

        // Quantized Qwen capabilities
        let capabilities = crate::backend::models::ModelCapabilities::quantized(crate::backend::models::arch::QWEN, 32768, candle_core::DType::F32); // Quantized models use native dtype from GGUF

        Ok(Self::new(model, eos_token_id, vocab_size, capabilities))
    }
}
