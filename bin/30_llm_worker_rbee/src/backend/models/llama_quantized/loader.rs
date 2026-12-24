//! Quantized Llama model loader
//!
//! Created by:
//! Refactored by: (split into components/loader, now uses helper functions)

use anyhow::{Context, Result};
use candle_core::Device;
use candle_transformers::models::quantized_llama::ModelWeights;
use std::path::Path;

use super::QuantizedLlamaModel;
use crate::backend::models::helpers::{extract_eos_token_id, extract_vocab_size, load_gguf_content};
use crate::engine::Progress;

impl QuantizedLlamaModel {
    /// Load quantized Llama model from GGUF file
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
        tracing::info!(path = ?path, "Loading GGUF model");

        // Narrate GGUF loading start
        tracing::info!("Loading GGUF model from {}", path.display());

        // Use helper function to load GGUF content
        let (mut file, content) = load_gguf_content(path, progress)?;

        // Narrate metadata inspection
        tracing::info!(
            "Inspecting GGUF metadata ({} keys found)",
            content.metadata.len()
        );

        // List all available metadata keys for debugging
        let available_keys: Vec<String> =
            content.metadata.keys().map(std::string::ToString::to_string).collect();
        tracing::debug!(keys = ?available_keys, "Available GGUF metadata keys");

        // Use helper functions to extract metadata
        let vocab_size = extract_vocab_size(&content, "llama")?;
        let eos_token_id = extract_eos_token_id(&content, 2); // Default EOS token for Llama

        // Narrate successful metadata extraction
        tracing::info!(
            "GGUF metadata: vocab={}, eos={}, tensors={}",
            vocab_size,
            eos_token_id,
            content.tensor_infos.len()
        );

        tracing::info!(
            vocab_size = vocab_size,
            eos_token_id = eos_token_id,
            tensors = content.tensor_infos.len(),
            "GGUF metadata loaded"
        );

        // Narrate model weight loading
        tracing::info!("Loading {} tensors from GGUF", content.tensor_infos.len());

        // Load model weights from GGUF
        let model = ModelWeights::from_gguf(content, &mut file, device).with_context(|| {
            // Narrate weight loading failure
            tracing::error!("Failed to load model weights from GGUF");
            "Failed to load model weights from GGUF"
        })?;

        // Narrate successful load
        tracing::info!("GGUF model loaded (vocab={}, eos={})", vocab_size, eos_token_id);

        tracing::info!("GGUF model loaded successfully");

        // Quantized model capabilities
        // Quantized models use native dtype from GGUF
        // We report F32 as the "dtype" but actual storage is quantized (Q4_K_M, Q8_0, etc.)
        // The quantization format is determined by the GGUF file, not this parameter
        let capabilities = crate::backend::models::ModelCapabilities::quantized(
            crate::backend::models::arch::LLAMA,
            2048, // Default GGUF context
            candle_core::DType::F32 // Computation dtype (dequantized tensors)
        );

        Ok(Self::new(model, eos_token_id, vocab_size, capabilities))
    }
}
