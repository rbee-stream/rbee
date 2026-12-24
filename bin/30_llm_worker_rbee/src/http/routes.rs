//! HTTP route configuration
//!
//! - `GET /health` - open to everybody
//! - `/v1/jobs` - the job routes of `rbee_jobs`, for callers with the token

use crate::backend::request_queue::RequestQueue;
use crate::http::middleware::{auth_middleware, AuthState};
use axum::{middleware, routing::get, Json, Router};
use rbee_jobs::{protocol_layer, Jobs};
use serde_json::{json, Value};
use std::sync::Arc;

async fn handle_health() -> Json<Value> {
    Json(json!({"status": "healthy"}))
}

/// Router of a worker whose engine reads `queue`. An empty `expected_token` means no authentication.
pub fn create_router(queue: RequestQueue, expected_token: String) -> Router {
    let jobs = Jobs::default();
    let accept = {
        let jobs = jobs.clone();
        move |request| crate::job_router::accept(&jobs, &queue, request)
    };
    let mut job_routes = rbee_jobs::routes(jobs, accept);
    if !expected_token.is_empty() {
        let auth_state = Arc::new(AuthState { expected_token });
        job_routes = job_routes.layer(middleware::from_fn_with_state(auth_state, auth_middleware));
    }
    Router::new()
        .route("/health", get(handle_health))
        .merge(job_routes)
        .layer(protocol_layer(env!("CARGO_PKG_VERSION")))
}
