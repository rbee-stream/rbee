//! Job creation and streaming HTTP endpoints
//!
//! Job-based architecture - ALL operations go through POST /v1/jobs
//!
//! This module is a thin HTTP wrapper that delegates to job_router for business logic.

use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::sse::{Event, Sse},
    Json,
};
use futures::stream::Stream;
use job_server::JobRegistry;
use observability_narration_core::sse_sink;
use std::{convert::Infallible, sync::Arc};

/// State for HTTP job endpoints
#[derive(Clone)]
pub struct SchedulerState {
    /// Registry for managing job lifecycle and payloads
    pub registry: Arc<JobRegistry<String>>,
    /// Runtime registry for live hive/worker state
    pub hive_registry: Arc<queen_rbee_telemetry_registry::TelemetryRegistry>,
}

/// Convert HTTP state to router state
impl From<SchedulerState> for crate::job_router::JobState {
    fn from(state: SchedulerState) -> Self {
        Self {
            registry: state.registry,
            hive_registry: state.hive_registry,
        }
    }
}

/// POST /v1/jobs - Create a new job (ALL operations)
///
/// Thin HTTP wrapper that delegates to job_router::create_job().
///
/// Example payloads:
/// - {"operation": "hive_list"}
/// - {"operation": "worker_spawn", "hive_id": "localhost", "model": "...", "worker": "cpu", "device": 0}
/// - {"operation": "infer", "hive_id": "localhost", "model": "...", "prompt": "...", ...}
pub async fn handle_create_job(
    State(state): State<SchedulerState>,
    Json(payload): Json<serde_json::Value>,
) -> Result<Json<crate::job_router::JobResponse>, (StatusCode, String)> {
    // Delegate to router
    crate::job_router::create_job(state.into(), payload)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

/// DELETE /v1/jobs/{job_id} - Cancel a job
///
///
/// Returns:
/// - 200 OK with job_id if cancelled successfully
/// - 404 NOT FOUND if job doesn't exist or cannot be cancelled
pub async fn handle_cancel_job(
    Path(job_id): Path<String>,
    State(state): State<SchedulerState>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let cancelled = state.registry.cancel_job(&job_id);

    if cancelled {
        Ok(Json(serde_json::json!({
            "job_id": job_id,
            "status": "cancelled"
        })))
    } else {
        Err((
            StatusCode::NOT_FOUND,
            format!("Job {} not found or cannot be cancelled (already completed/failed)", job_id),
        ))
    }
}

/// GET /v1/jobs/{job_id}/stream - Stream job results via SSE
///
/// Opening the stream starts the job. Every event on the job's channel (narration,
/// data and tokens) is sent as JSON with a `type` field. When the job finishes its
/// channel closes, and the stream ends with `[DONE]`, `[ERROR] <message>` or
/// `[CANCELLED]` depending on how the job ended.
pub async fn handle_stream_job(
    Path(job_id): Path<String>,
    State(state): State<SchedulerState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    // Take the receiver (can only be done once per job)
    let sse_rx_opt = sse_sink::take_job_receiver(&job_id);
    let registry = state.registry.clone();

    // Only start the job if this is the first stream for it; otherwise the job would
    // run without anyone receiving its output.
    if sse_rx_opt.is_some() {
        let _ = crate::job_router::execute_job(job_id.clone(), state.into()).await;
    }

    let stream = async_stream::stream! {
        let Some(mut sse_rx) = sse_rx_opt else {
            yield Ok(Event::default().data(format!("[ERROR] Job {job_id} not found or already being streamed")));
            return;
        };

        // Forget the job when the stream ends, including when the client disconnects early.
        let _cleanup = JobCleanup { registry: registry.clone(), job_id: job_id.clone() };

        // The sender is removed when the job finishes, which ends this loop.
        while let Some(event) = sse_rx.recv().await {
            let json = serde_json::to_string(&event).unwrap_or_else(|_| {
                r#"{"type":"error","message":"Failed to serialize event"}"#.to_string()
            });
            yield Ok(Event::default().data(json));
        }

        let signal = match registry.get_job_state(&job_id) {
            Some(job_server::JobState::Failed(err)) => format!("[ERROR] {err}"),
            Some(job_server::JobState::Cancelled) => "[CANCELLED]".to_string(),
            _ => "[DONE]".to_string(),
        };
        yield Ok(Event::default().data(signal));
    };

    Sse::new(stream)
}

/// Removes a job and its SSE channel when dropped
struct JobCleanup {
    registry: Arc<JobRegistry<String>>,
    job_id: String,
}

impl Drop for JobCleanup {
    fn drop(&mut self) {
        self.registry.remove_job(&self.job_id);
        sse_sink::remove_job_channel(&self.job_id);
    }
}
