//! The worker's routes
//!
//! - `GET /health` - open to everybody
//! - `/v1/jobs` - the job routes of `rbee_jobs`, for callers with the token

use crate::common::SamplingConfig;
use crate::engine::{Phase, Progress, Queue, MAX_WAITING};
use axum::{
    extract::Request,
    http::StatusCode,
    middleware::{from_fn, Next},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use rbee_contract::{resolve, ErrorCode, JobError, Sampling, WorkerHealth, WorkerRequest};
use rbee_jobs::{bearer, protocol_layer, same_secret, Jobs, Policy};
use serde_json::json;
use tokio_util::sync::CancellationToken;

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone)]
pub(crate) struct Worker {
    /// Id of the model it serves
    pub(crate) model: String,
    pub(crate) progress: Progress,
    pub(crate) queue: Queue,
    pub(crate) jobs: Jobs,
    pub(crate) stopping: CancellationToken,
}

/// Router of a worker. An empty `token` means no authentication.
pub(crate) fn routes(worker: Worker, token: String) -> Router {
    let health = {
        let worker = worker.clone();
        move || async move { worker.health() }
    };
    let mut jobs = rbee_jobs::routes(worker.jobs.clone(), move |request| worker.accept(request));
    if !token.is_empty() {
        jobs = jobs.layer(from_fn(move |request: Request, next: Next| {
            let refusal = refusal(&request, &token);
            async move {
                match refusal {
                    Some(refusal) => refusal,
                    None => next.run(request).await,
                }
            }
        }));
    }
    Router::new().route("/health", get(health)).merge(jobs).layer(protocol_layer(VERSION))
}

/// The answer to a request without the right token
fn refusal(request: &Request, expected: &str) -> Option<Response> {
    let (error, message) = match bearer(request.headers()) {
        Some(token) if same_secret(token, expected) => return None,
        Some(_) => ("invalid_token", "The bearer token is not this worker's RBEE_WORKER_TOKEN."),
        None => ("token_required", "This worker requires RBEE_WORKER_TOKEN as a bearer token."),
    };
    tracing::warn!("Refused a request: {error}");
    Some((StatusCode::UNAUTHORIZED, Json(json!({"error": error, "message": message}))).into_response())
}

impl Worker {
    fn health(&self) -> (StatusCode, Json<WorkerHealth>) {
        let (phase, idle) = self.progress.read();
        let idle_ms = idle.as_millis() as u64;
        match phase {
            Phase::Loading => (StatusCode::SERVICE_UNAVAILABLE, Json(WorkerHealth::Loading { idle_ms })),
            Phase::Ready | Phase::Busy => {
                let (model, version) = (self.model.clone(), VERSION.to_string());
                (StatusCode::OK, Json(WorkerHealth::Ready { busy: phase == Phase::Busy, idle_ms, model, version }))
            }
        }
    }

    /// Start the job for a request
    fn accept(&self, request: WorkerRequest) -> Result<String, JobError> {
        let WorkerRequest::Infer(request) = request;
        if resolve(&request.model, [self.model.as_str()]).is_err() {
            let message = format!("This worker serves '{}' and not '{}'", self.model, request.model);
            return Err(JobError::new(ErrorCode::InvalidRequest, message));
        }
        let unavailable = |message: String| JobError::new(ErrorCode::Unavailable, message);
        if self.stopping.is_cancelled() {
            return Err(unavailable("This worker is stopping".into()));
        }
        if self.progress.is_loading() {
            return Err(unavailable("This worker is still loading its model".into()));
        }
        let place = self
            .queue
            .place()
            .ok_or_else(|| unavailable(format!("This worker is busy: {MAX_WAITING} requests wait already")))?;
        let queue = self.queue.clone();
        let config = sampling_config(request.sampling);
        self.jobs.start(Policy::WhileWatched, move |ctx| async move {
            queue.answer(place, request.input, config, ctx).await
        })
    }
}

/// The only place that gives a default to what a request leaves out
fn sampling_config(sampling: Sampling) -> SamplingConfig {
    SamplingConfig {
        temperature: sampling.temperature.unwrap_or(1.0),
        top_p: sampling.top_p.unwrap_or(0.9),
        top_k: sampling.top_k.unwrap_or(50),
        repetition_penalty: sampling.repetition_penalty.unwrap_or(1.0),
        repeat_last_n: 64,
        min_p: 0.0,
        stop_sequences: vec![],
        stop_strings: sampling.stop,
        seed: sampling.seed.unwrap_or_else(random_seed),
        max_tokens: sampling.max_tokens.unwrap_or(512),
    }
}

/// A fresh random seed (std's hasher keys are randomly initialised per instance)
fn random_seed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_fill_only_what_was_left_out() {
        let config = sampling_config(Sampling::default());
        assert_eq!((config.max_tokens, config.temperature), (512, 1.0));
        assert_eq!((config.top_p, config.top_k, config.repetition_penalty), (0.9, 50, 1.0));

        let asked = Sampling { max_tokens: Some(3), temperature: Some(0.0), seed: Some(7), ..Default::default() };
        let config = sampling_config(asked);
        assert_eq!((config.max_tokens, config.temperature, config.seed), (3, 0.0, 7));
    }
}
