//! Job routing and operation dispatch
//!
//! Centralized job routing logic for all operations
//!
//! This module handles:
//! - Parsing operation payloads into a typed QueenRequest
//! - Routing operations to appropriate handlers
//! - Job lifecycle management (create, register, execute)
//!
//! # Architecture
//!
//! ```text
//! POST /v1/jobs (JSON payload)
//!     ↓
//! job_router::route_job()
//!     ↓
//! Parse into QueenRequest
//!     ↓
//! Match and dispatch to handler
//!     ↓
//! Execute async in background
//!     ↓
//! Stream results via SSE
//! ```

use anyhow::Result;
use job_server::JobRegistry;
use observability_narration_core::n;
use rbee_contract::{JobAccepted, QueenRequest};
use serde::Deserialize;
use std::sync::Arc;

use super::hive_forwarder;

/// State required for job routing and execution
#[derive(Clone)]
pub struct JobState {
    /// Job registry for tracking job lifecycle
    pub registry: Arc<JobRegistry<String>>,
    /// Telemetry registry for hives and workers
    pub hive_registry: Arc<queen_rbee_telemetry_registry::TelemetryRegistry>,
}

/// Create a new job and store its payload
///
/// This is the clean public API for job creation.
/// Called by HTTP layer to create jobs.
pub async fn create_job(state: JobState, payload: serde_json::Value) -> Result<JobAccepted> {
    let job_id = state.registry.create_job();

    state.registry.set_payload(&job_id, payload);

    // Create job-specific SSE channel for isolation
    observability_narration_core::sse_sink::create_job_channel(job_id.clone(), 1000);

    n!("job_create", "Job {} created, waiting for client connection", job_id);

    Ok(JobAccepted::new(job_id))
}

/// Execute a job by retrieving its payload and streaming results
///
/// This is the clean public API for job execution.
/// Called by HTTP layer when client connects to SSE stream.
pub async fn execute_job(
    job_id: String,
    state: JobState,
) -> impl futures::stream::Stream<Item = String> {
    let registry = state.registry.clone();
    let hive_registry = state.hive_registry.clone();

    job_server::execute_and_stream(
        job_id,
        registry.clone(),
        move |job_id, payload| route_operation(job_id, payload, registry, hive_registry),
        None,
    )
    .await
}

/// Internal: Route operation to appropriate handler
///
/// This parses the payload and dispatches to the correct operation handler.
async fn route_operation(
    job_id: String,
    payload: serde_json::Value,
    registry: Arc<JobRegistry<String>>,
    hive_registry: Arc<queen_rbee_telemetry_registry::TelemetryRegistry>,
) -> Result<()> {
    let state = JobState { registry, hive_registry };
    let request =
        QueenRequest::deserialize(&payload).map_err(|e| anyhow::anyhow!("Failed to parse operation: {}", e))?;

    n!("route_job", "Executing operation: {}", payload["operation"].as_str().unwrap_or_default());

    match request {
        // ═══════════════════════════════════════════════════════════════════════
        // QUEEN OPERATIONS
        // ═══════════════════════════════════════════════════════════════════════
        
        QueenRequest::Status => {
            n!("status", "📊 Fetching live status from worker registry");

            // Get all online workers (workers with recent telemetry from their hive)
            let online_workers = state.hive_registry.list_online_workers();

            if online_workers.is_empty() {
                n!(
                    "status_empty",
                    "No online workers found.\n\n\
                    Workers appear here once their hive is connected to the queen.\n\n\
                    To spawn a worker:\n\n  \
                    rbee worker spawn --model <model> --worker <cpu|cuda|metal>"
                );
                return Ok(());
            }

            // Display workers
            // ProcessStats has different fields than WorkerInfo
            let mut all_rows = Vec::new();
            for worker in &online_workers {
                all_rows.push(serde_json::json!({
                    "worker_id": format!("{}-{}", worker.group, worker.instance),
                    "model": worker.model.as_deref().unwrap_or("unknown"),
                    "device": &worker.group,
                    "port": worker.instance.parse::<u16>().unwrap_or(0),
                    "status": if worker.gpu_util_pct == 0.0 { "idle" } else { "busy" },
                    "gpu_util": format!("{:.1}%", worker.gpu_util_pct),
                    "vram_mb": worker.vram_mb,
                }));
            }

            n!("status_result", "Live Status ({} worker(s))", online_workers.len());
            observability_narration_core::sse_sink::emit_data(
                &job_id,
                "status",
                serde_json::Value::Array(all_rows),
            );
        }

        // ⚠️  CRITICAL: Infer is handled in QUEEN, not forwarded to HIVE!
        //
        // Why?
        // - Queen needs direct control for scheduling/load balancing
        // - Hive only manages worker LIFECYCLE (spawn/stop/list)
        // - Queen → Worker is DIRECT HTTP (no job-server on worker side)
        // - This eliminates a hop and simplifies the inference hot path
        QueenRequest::Infer { request, .. } => {
            use queen_rbee_scheduler::{JobRequest, JobScheduler, SimpleScheduler};

            n!("infer_start", "🤖 Starting inference: model={}", request.model);

            let job_request = JobRequest { job_id: job_id.clone(), infer: request };

            let scheduler = SimpleScheduler::new(state.hive_registry.clone());

            let schedule_result = scheduler
                .schedule(job_request.clone())
                .await
                .map_err(|e| anyhow::anyhow!("Scheduling failed: {}", e))?;

            // Tokens go to the client on the job's SSE stream. send_token waits for room,
            // and fails once the client is gone, which stops the worker request.
            let token_job_id = job_id.clone();
            scheduler
                .execute_job(schedule_result, job_request, |text| {
                    let job_id = token_job_id.clone();
                    async move {
                        if observability_narration_core::sse_sink::send_token(&job_id, text).await {
                            Ok(())
                        } else {
                            Err(queen_rbee_scheduler::SchedulerError::Other(
                                "client disconnected".to_string(),
                            ))
                        }
                    }
                })
                .await
                .map_err(|e| anyhow::anyhow!("Job execution failed: {}", e))?;

            n!("infer_success", "✅ Inference complete");
        }

        // ═══════════════════════════════════════════════════════════════════════
        // FORWARDING TO HIVE
        // ═══════════════════════════════════════════════════════════════════════
        // All worker/model operations are forwarded to rbee-hive
        QueenRequest::Hive { hive_id, operation } => {
            hive_forwarder::forward_to_hive(hive_id, operation, &state.hive_registry).await?;
        }
    }

    Ok(())
}
