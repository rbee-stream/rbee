//! POST /v1/jobs endpoint - Create job (job-based architecture)
//!
//! Modified by: (updated to use Mutex-wrapped backend)
//! Modified by: (renamed to /v1/inference, added \[DONE\] marker)
//! Modified by: (added narration channel for real-time user visibility)
//! Modified by: (real-time streaming with request queue)
//! Modified by: (fixed streaming hang - removed blocking `narration_stream`)
//! Modified by: (dual-call pattern - POST returns JSON, not SSE)
//! Modified by: (job-based architecture with operations-contract)

use crate::http::routes::WorkerState;
use axum::{extract::State, Json};
use serde::Serialize;

/// Response from creating a job
///
/// Dual-call pattern response
#[derive(Debug, Serialize)]
pub struct CreateJobResponse {
    pub job_id: String,
    pub sse_url: String,
}

/// Handle POST /v1/jobs - Create job from Operation (job-based architecture)
///
/// Thin HTTP wrapper that delegates to job_router::create_job()
/// Accepts Operation enum from operations-contract (mirrors Hive/Queen pattern)
///
/// - Server generates `job_id` (client doesn't provide it)
/// - Returns JSON with `job_id` and `sse_url`
/// - Client then calls GET /v1/jobs/{job_id}/stream for SSE
pub async fn handle_create_job(
    State(state): State<WorkerState>,
    Json(payload): Json<serde_json::Value>,
) -> Result<Json<crate::job_router::JobResponse>, (axum::http::StatusCode, String)> {
    // Delegate to job_router (mirrors Hive pattern)
    let job_state = crate::job_router::JobState {
        registry: state.registry,
        queue: state.queue,
    };

    crate::job_router::create_job(job_state, payload)
        .await
        .map(Json)
        .map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}
