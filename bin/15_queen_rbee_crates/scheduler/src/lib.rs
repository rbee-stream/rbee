#![warn(missing_docs)]
#![warn(clippy::all)]

//! queen-rbee-scheduler
//!
//! **Category:** Orchestration
//! **Pattern:** Strategy Pattern (pluggable scheduler implementations)
//!
//! # Purpose
//!
//! General-purpose job scheduler for rbee. Routes jobs to appropriate workers based on:
//! - **Job type:** LLM inference, image generation, batch processing, distributed inference
//! - **Worker type:** Bespoke workers (Candle), adapters (llama.cpp, vLLM, ComfyUI)
//! - **Resource requirements:** VRAM, CPU, multi-GPU
//! - **Custom policies:** Cost, latency, geo-location, compliance
//!
//! # Implementation
//!
//! Simple first-available scheduler:
//! - Find workers serving requested model
//! - Filter by online + available status
//! - Return first match (no load balancing)

mod simple;
mod types;

pub use simple::SimpleScheduler;
pub use types::ScheduleResult;

use rbee_contract::{InferRequest, JobError};

/// Job scheduler trait
///
/// Implementations decide which worker should handle a job request.
///
/// Supports multiple job types:
/// - LLM inference (text generation)
/// - Image generation (Stable Diffusion, ComfyUI)
/// - Batch processing (vLLM)
/// - Distributed inference (multi-GPU)
///
/// # Implementations
///
/// - `SimpleScheduler` - First available worker
///
/// # Example
///
/// ```rust,no_run
/// use queen_rbee_scheduler::{JobScheduler, SimpleScheduler};
/// use queen_rbee_telemetry_registry::TelemetryRegistry;
/// use rbee_contract::{InferRequest, Input, Sampling};
/// use rbee_daemon::{Peers, HIVE};
/// use std::sync::Arc;
///
/// # async fn example() -> Result<(), rbee_contract::JobError> {
/// let registry = Arc::new(TelemetryRegistry::new());
/// let hives = Peers { state_dir: "/home/me/.local/state/rbee".into(), daemon: &HIVE, remote: None };
/// let scheduler = SimpleScheduler::new(registry, rbee_jobs::JobClient::http(), hives);
///
/// let request = InferRequest {
///     model: "meta-llama/Llama-3-8b".to_string(),
///     input: Input::Prompt { prompt: "Hello!".to_string() },
///     sampling: Sampling { max_tokens: Some(20), ..Default::default() },
/// };
///
/// let result = scheduler.schedule(&request).await?;
/// println!("Selected worker: {}", result.worker_id);
/// # Ok(())
/// # }
/// ```
#[async_trait::async_trait]
pub trait JobScheduler: Send + Sync {
    /// Schedule a job request
    ///
    /// Finds the best worker for the request and returns routing information.
    ///
    /// # Arguments
    ///
    /// * `request` - Inference with model, prompt, parameters
    ///
    /// # Returns
    ///
    /// * `Ok(ScheduleResult)` - Worker selected, contains worker_id and its hive
    /// * `Err(JobError)` - No workers available or scheduling failed
    async fn schedule(&self, request: &InferRequest) -> Result<ScheduleResult, JobError>;
}
