// Llama model components
//
// Extracted from mod.rs for better organization.
// Contains the model struct and its data structures.

use candle_core::Device;
use candle_transformers::models::llama::{Cache, Config, Llama};

/// Llama model wrapper
///
/// Wraps candle-transformers Llama with its natural interface
#[derive(Debug)]
pub struct LlamaModel {
    pub(super) model: Llama,
    pub(super) cache: Cache,
    pub(super) config: Config,
    pub(super) vocab_size: usize,
    pub(super) device: Device,
    pub(super) capabilities: crate::backend::models::ModelCapabilities,
}

impl LlamaModel {
    /// Create a new LlamaModel instance
    ///
    /// Constructor for use by loader
    pub(super) fn new(
        model: Llama,
        cache: Cache,
        config: Config,
        vocab_size: usize,
        device: Device,
        capabilities: crate::backend::models::ModelCapabilities,
    ) -> Self {
        Self { model, cache, config, vocab_size, device, capabilities }
    }
}
