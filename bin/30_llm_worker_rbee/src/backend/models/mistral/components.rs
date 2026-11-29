//! Mistral model components
//!
//! Created by:
//! Refactored by: (split into components/loader)

use candle_transformers::models::mistral::Model;

/// Mistral model wrapper
///
/// Wraps candle-transformers Mistral with its natural interface
#[derive(Debug)]
pub struct MistralModel {
    pub(super) model: Model,
    pub(super) vocab_size: usize,
    pub(super) capabilities: crate::backend::models::ModelCapabilities,
}

impl MistralModel {
    /// Create a new MistralModel instance
    ///
    /// Constructor for internal use by loader
    pub(super) fn new(
        model: Model,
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
