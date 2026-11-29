//! Quantized Llama model components
//!
//! Created by:
//! Refactored by: (split into components/loader)

use candle_transformers::models::quantized_llama::ModelWeights;

/// Quantized Llama model wrapper for GGUF files
///
/// Wraps candle-transformers `quantized_llama` with GGUF support
#[derive(Debug)]
pub struct QuantizedLlamaModel {
    pub(super) model: ModelWeights,
    pub(super) eos_token_id: u32,
    pub(super) vocab_size: usize,
    pub(super) capabilities: crate::backend::models::ModelCapabilities,
}

impl QuantizedLlamaModel {
    /// Create a new QuantizedLlamaModel instance
    ///
    /// Constructor for internal use by loader
    pub(super) fn new(
        model: ModelWeights,
        eos_token_id: u32,
        vocab_size: usize,
        capabilities: crate::backend::models::ModelCapabilities,
    ) -> Self {
        Self {
            model,
            eos_token_id,
            vocab_size,
            capabilities,
        }
    }
}
