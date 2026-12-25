//! The worker's routes
//!
//! - `GET /health` - open to everybody
//! - `/v1/jobs` - the job routes of `rbee_jobs`, for callers with the token

use crate::engine::{Phase, Progress, Queue, MAX_WAITING};
use crate::sampling::SamplingConfig;
use axum::{
    extract::Request,
    http::StatusCode,
    middleware::{from_fn, Next},
    routing::get,
    Json, Router,
};
use rbee_contract::{resolve, AccessCode, ErrorCode, Input, JobError, Refusal, WorkerHealth, WorkerRequest};
use rbee_jobs::{bearer, protocol_layer, refusal, same_secret, Jobs, Policy};
use tokio_util::sync::CancellationToken;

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
            let known = check_token(&request, &token);
            async move {
                match known {
                    Ok(()) => next.run(request).await,
                    Err(refused) => refusal(refused),
                }
            }
        }));
    }
    Router::new().route("/health", get(health)).merge(jobs).layer(protocol_layer())
}

fn check_token(request: &Request, expected: &str) -> Result<(), Refusal> {
    let (code, message) = match bearer(request.headers()) {
        Some(token) if same_secret(token, expected) => return Ok(()),
        Some(_) => (AccessCode::InvalidToken, "The bearer token is not this worker's RBEE_WORKER_TOKEN."),
        None => (AccessCode::TokenRequired, "This worker requires RBEE_WORKER_TOKEN as a bearer token."),
    };
    tracing::warn!("Refused a request: {message}");
    Err(Refusal::new(code, message))
}

impl Worker {
    fn health(&self) -> (StatusCode, Json<WorkerHealth>) {
        let (phase, idle) = self.progress.read();
        let idle_ms = idle.as_millis() as u64;
        match phase {
            Phase::Loading => (StatusCode::SERVICE_UNAVAILABLE, Json(WorkerHealth::Loading { idle_ms })),
            Phase::Ready | Phase::Busy => {
                let model = self.model.clone();
                (StatusCode::OK, Json(WorkerHealth::Ready { busy: phase == Phase::Busy, idle_ms, model }))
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
        if matches!(&request.input, Input::Messages { messages } if messages.is_empty()) {
            return Err(JobError::new(ErrorCode::InvalidRequest, "messages must not be empty"));
        }
        let config = SamplingConfig::resolve(request.sampling)?;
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
        self.jobs.start(Policy::WhileWatched, move |ctx| async move {
            queue.answer(place, request.input, config, ctx).await
        })
    }
}
