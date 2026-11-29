// Mixtral MoE model components
//
// Created by:
// Purpose: Mixtral-8x7B MoE safetensors support
// Reference: candle-transformers/src/models/mixtral.rs

use candle_core::Device;
use candle_transformers::models::mixtral::Model as MixtralCandle;

/// Mixtral MoE model wrapper for safetensors files
///
/// Wraps candle-transformers `mixtral` with safetensors support
/// Supports Mixtral-8x7B and other Mixtral MoE architectures
///
/// # MoE Architecture
/// - Multiple expert networks (typically 8)
/// - Top-k routing (typically top-2)
/// - Sparse activation (only selected experts process each token)
/// - Based on Mistral architecture with MoE layers
pub struct MixtralModel {
    pub(super) model: MixtralCandle,
    /// Kept to rebuild the model, which is how its KV cache is cleared
    pub(super) config: candle_transformers::models::mixtral::Config,
    pub(super) safetensor_files: Vec<std::path::PathBuf>,
    pub(super) eos_token_id: u32,
    pub(super) vocab_size: usize,
    pub(super) num_experts: usize,
    pub(super) experts_per_tok: usize,
    // Device stored for future cache reset implementation (see llama/mod.rs reset_cache)
    #[allow(dead_code)]
    pub(super) device: Device,
    pub(super) capabilities: crate::backend::models::ModelCapabilities,
}

impl MixtralModel {
    /// Create a new MixtralModel instance
    ///
    /// Constructor for internal use by loader
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        model: MixtralCandle,
        config: candle_transformers::models::mixtral::Config,
        safetensor_files: Vec<std::path::PathBuf>,
        eos_token_id: u32,
        vocab_size: usize,
        num_experts: usize,
        experts_per_tok: usize,
        device: Device,
        capabilities: crate::backend::models::ModelCapabilities,
    ) -> Self {
        Self {
            model,
            config,
            safetensor_files,
            eos_token_id,
            vocab_size,
            num_experts,
            experts_per_tok,
            device,
            capabilities,
        }
    }
}
