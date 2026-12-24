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
pub use types::{JobRequest, ScheduleResult, SchedulerError};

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
/// use queen_rbee_scheduler::{JobRequest, JobScheduler, SimpleScheduler};
/// use queen_rbee_telemetry_registry::TelemetryRegistry;
/// use rbee_contract::{InferRequest, Input, Sampling};
/// use std::sync::Arc;
///
/// # async fn example() -> anyhow::Result<()> {
/// let registry = Arc::new(TelemetryRegistry::new());
/// let scheduler = SimpleScheduler::new(registry);
///
/// let request = JobRequest {
///     job_id: "job-123".to_string(),
///     infer: InferRequest {
///         model: "meta-llama/Llama-3-8b".to_string(),
///         input: Input::Prompt { prompt: "Hello!".to_string() },
///         sampling: Sampling { max_tokens: Some(20), ..Default::default() },
///     },
/// };
///
/// let result = scheduler.schedule(request).await?;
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
    /// * `request` - Job request with model, prompt, parameters
    ///
    /// # Returns
    ///
    /// * `Ok(ScheduleResult)` - Worker selected, contains worker_id and URL
    /// * `Err(SchedulerError)` - No workers available or scheduling failed
    async fn schedule(&self, request: JobRequest) -> Result<ScheduleResult, SchedulerError>;
}
