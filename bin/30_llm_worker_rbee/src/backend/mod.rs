// Audited 2025-10-18 - ✅ CLEAN - Backend module structure

//! Inference backend implementation
//!
//! Created by:
//! Refactored by: (split into focused modules)
//! Modified by: (added multi-model support with enum pattern)
//! Modified by: (added GGUF tokenizer extraction)
//! Modified by: (made `gguf_tokenizer` public for testing)

pub mod chat_template;
pub mod generate;
pub mod gguf_tokenizer;
mod inference;
pub mod models;
mod sampling;
mod tokenizer_loader;
// Real-time streaming modules
pub mod generation_engine;
pub mod request_queue;
// Traits module - interface definitions
pub mod traits;

pub use inference::CandleInferenceBackend;
