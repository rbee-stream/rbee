//! POST /v1/jobs endpoint - Create job (job-based architecture)
//!
//! Modified by: (updated to use Mutex-wrapped backend)
//! Modified by: (renamed to /v1/inference, added \[DONE\] marker)
//! Modified by: (real-time streaming with request queue)
//! Modified by: (fixed streaming hang - removed blocking `narration_stream`)
//! Modified by: (dual-call pattern - POST returns JSON, not SSE)

use crate::http::routes::WorkerState;
use axum::{extract::State, Json};
use rbee_contract::JobAccepted;

/// Handle POST /v1/jobs - Create job from a WorkerRequest (job-based architecture)
///
/// Thin HTTP wrapper that delegates to job_router::create_job()
///
/// - Server generates `job_id` (client doesn't provide it)
/// - Returns JSON with `job_id` and `sse_url`
/// - Client then calls GET /v1/jobs/{job_id}/stream for SSE
pub async fn handle_create_job(
    State(state): State<WorkerState>,
    Json(payload): Json<serde_json::Value>,
) -> Result<Json<JobAccepted>, (axum::http::StatusCode, String)> {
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
