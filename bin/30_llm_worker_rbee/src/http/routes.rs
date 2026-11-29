//! HTTP route configuration
//!
//! Modified by: (updated to use Mutex-wrapped backend)
//! Modified by: (added loading progress, renamed inference endpoint)
//! Modified by: (real-time streaming with request queue)
//! Modified by: (dual-call pattern with job registry)
//!
//! # Endpoints
//! - `GET /health` - Health check endpoint
//! - `GET /v1/ready` - Worker readiness check -
//! - `POST /v1/inference` - Create inference job (JSON) -
//! - `GET /v1/inference/{job_id}/stream` - Stream job results (SSE) -
//! - `GET /v1/loading/progress` - Model loading progress (SSE) -
//!
//! # Middleware
//! - Correlation ID middleware (extracts/generates X-Correlation-ID)
//!
//! # Spec References
//! - M0-W-1320: Health endpoint
//! - M0-W-1330: Execute endpoint (now /v1/inference)
//! - WORK-3040: Correlation ID middleware
//! - `SSE_IMPLEMENTATION_PLAN.md` Phase 2: Loading progress
//! - `SSE_IMPLEMENTATION_PLAN.md` Phase 3: Inference streaming
//! - `STREAMING_REFACTOR_PLAN.md`: Real-time token streaming

use crate::backend::request_queue::{RequestQueue, TokenResponse};
use crate::http::{jobs, middleware::auth_middleware, stream};
use axum::{
    middleware::{self},
    routing::{get, post},
    Json, Router,
};
use job_server::JobRegistry;
// Correlation_middleware removed from narration-core
// TODO: Re-implement if needed for request tracing
// use observability_narration_core::axum::correlation_middleware;
use serde::Serialize;
use std::sync::Arc;

/// Shared state for worker routes
///
/// Combines queue and registry for dual-call pattern
/// Registry is generic over `TokenResponse` type
#[derive(Clone)]
pub struct WorkerState {
    pub queue: Arc<RequestQueue>,
    pub registry: Arc<JobRegistry<TokenResponse>>,
}

/// Create HTTP router with all endpoints and middleware
///
/// # Arguments
/// * `queue` - Request queue for inference requests
/// * `registry` - Job registry for dual-call pattern
/// * `expected_token` - API token for authentication
///
/// # Returns
/// Router with all endpoints and middleware configured
///
pub fn create_router(
    queue: Arc<RequestQueue>,
    registry: Arc<JobRegistry<TokenResponse>>,
    expected_token: String,
) -> Router {
    // Simple health endpoint (public, no auth)
    // Returns basic status without backend access
    #[derive(Serialize)]
    struct HealthResponse {
        status: String,
    }

    async fn handle_health() -> Json<HealthResponse> {
        Json(HealthResponse { status: "healthy".to_string() })
    }

    // Public routes (no auth)
    let public_routes = Router::new().route("/health", get(handle_health));

    // Create shared state for worker routes
    let worker_state = WorkerState { queue, registry };

    // Worker routes (protected)
    // Job-based architecture - POST /v1/jobs creates job, GET streams results
    // Dual-call pattern preserved
    let worker_routes = Router::new()
        .route("/v1/jobs", post(jobs::handle_create_job))
        .route("/v1/jobs/{job_id}/stream", get(stream::handle_stream_job))
        // Keep old endpoints for backwards compatibility (deprecated)
        .route("/v1/inference", post(jobs::handle_create_job))
        .route("/v1/inference/{job_id}/stream", get(stream::handle_stream_job))
        .with_state(worker_state);

    // Apply auth middleware if token is provided (network mode)
    // Empty token = local mode (no auth, but main.rs ensures 127.0.0.1 binding)
    let protected_routes = if expected_token.is_empty() {
        worker_routes
    } else {
        let auth_state = Arc::new(crate::http::middleware::AuthState { expected_token });
        worker_routes.layer(middleware::from_fn_with_state(auth_state, auth_middleware))
    };

    // Merge public and protected routes
    // Correlation_middleware removed (narration-core no longer provides axum module)
    Router::new().merge(public_routes).merge(protected_routes)
    // TODO: Re-implement correlation_middleware if needed for request tracing
    // .layer(middleware::from_fn(correlation_middleware))
}

// ---
// Built by Foundation-Alpha 🏗️
