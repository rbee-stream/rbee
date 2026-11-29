// Gemma model components
//
// Created by:
// Purpose: Gemma safetensors support (completes existing GGUF support)
// Reference: candle-transformers/src/models/gemma.rs

use candle_core::Device;
use candle_transformers::models::gemma::Model;

/// Gemma model wrapper for safetensors files
///
/// Wraps candle-transformers `gemma` with safetensors support
/// Completes Gemma support (we already have GGUF via gemma_quantized)
pub struct GemmaModel {
    pub(super) model: Model,
    pub(super) eos_token_id: u32,
    pub(super) vocab_size: usize,
    // Device stored for future cache reset implementation (see llama/mod.rs reset_cache)
    #[allow(dead_code)]
    pub(super) device: Device,
    pub(super) capabilities: crate::backend::models::ModelCapabilities,
}

impl GemmaModel {
    /// Create a new GemmaModel instance
    ///
    /// Constructor for internal use by loader
    pub(super) fn new(
        model: Model,
        eos_token_id: u32,
        vocab_size: usize,
        device: Device,
        capabilities: crate::backend::models::ModelCapabilities,
    ) -> Self {
        Self { model, eos_token_id, vocab_size, device, capabilities }
    }
}
