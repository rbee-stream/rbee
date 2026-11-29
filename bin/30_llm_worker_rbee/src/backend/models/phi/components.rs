//! Phi model components
//!
//! Created by:
//! Refactored by: (split into components/loader)

use candle_transformers::models::phi::Model;

/// Phi model wrapper
///
/// Wraps candle-transformers Phi with its natural interface
pub struct PhiModel {
    pub(super) model: Model,
    pub(super) vocab_size: usize,
    pub(super) capabilities: crate::backend::models::ModelCapabilities,
}

impl PhiModel {
    /// Create a new PhiModel instance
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
