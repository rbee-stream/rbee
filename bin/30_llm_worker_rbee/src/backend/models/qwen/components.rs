//! Qwen model components
//!
//! Created by:
//! Refactored by: (split into components/loader)

use candle_transformers::models::qwen2::ModelForCausalLM;

/// Qwen model wrapper
///
/// Wraps candle-transformers Qwen2 with its natural interface
#[derive(Debug)]
pub struct QwenModel {
    pub(super) model: ModelForCausalLM,
    pub(super) vocab_size: usize,
    pub(super) capabilities: crate::backend::models::ModelCapabilities,
}

impl QwenModel {
    /// Create a new QwenModel instance
    ///
    /// Constructor for internal use by loader
    pub(super) fn new(
        model: ModelForCausalLM,
        vocab_size: usize,
        capabilities: crate::backend::models::ModelCapabilities,
    ) -> Self {
        Self {
            model,
            vocab_size,
            capabilities,
        }
    }
}
