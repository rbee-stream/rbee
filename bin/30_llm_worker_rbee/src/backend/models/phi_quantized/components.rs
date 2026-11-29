//! Quantized Phi model components
//!
//! Created by:
//! Refactored by: (split into components/loader)

use candle_transformers::models::quantized_phi3::ModelWeights;

/// Quantized Phi model wrapper for GGUF files
///
/// Wraps candle-transformers `quantized_phi3` with GGUF support
pub struct QuantizedPhiModel {
    pub(super) model: ModelWeights,
    pub(super) eos_token_id: u32,
    pub(super) vocab_size: usize,
    pub(super) capabilities: crate::backend::models::ModelCapabilities,
}

impl QuantizedPhiModel {
    /// Create a new QuantizedPhiModel instance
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
