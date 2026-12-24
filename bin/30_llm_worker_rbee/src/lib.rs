// Audited 2025-10-18 - ✅ CLEAN - Module structure

//! llm-worker-rbee - Candle-based Llama-2 inference library
//!
//! Rewrite: Uses `candle-transformers::models::llama::Llama` directly
//! instead of custom layer implementations.
//!
//! Architecture:
//! - `SafeTensors` model loading via `VarBuilder`
//! - `HuggingFace` tokenizers integration
//! - Multi-backend support (CPU, CUDA, Accelerate)
//! - Worker integration via `InferenceBackend` trait
//!
//! Created by: (Foundation)
//! Modified by: (Removed all deprecated modules)
//! Modified by: (Added `token_output_stream` module)
//! Modified by: (Integrated worker-common and worker-http)

pub mod args;
pub mod backend;
pub mod common;
pub mod device;
pub mod http;
pub mod job_router; // Job-based architecture
pub mod settings;
pub mod token_output_stream;

// Re-export commonly used types
pub use backend::CandleInferenceBackend;
pub use common::{InferenceResult, SamplingConfig, StopReason};
pub use http::{create_router, HttpServer, InferenceBackend};

/// The router of a worker that serves `backend`, whose engine runs from now on.
pub fn setup_worker_with_backend(
    backend: CandleInferenceBackend,
    expected_token: String,
) -> axum::Router {
    let (queue, requests) = backend::request_queue::RequestQueue::new();
    backend::generation_engine::GenerationEngine::new(backend, requests).start();
    create_router(queue, expected_token)
}
