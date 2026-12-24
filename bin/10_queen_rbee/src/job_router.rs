//! Starts the job of each operation that `POST /v1/jobs` takes

use queen_rbee_scheduler::{JobScheduler, SimpleScheduler};
use queen_rbee_telemetry_registry::TelemetryRegistry;
use rbee_contract::{JobError, ProcessStats, QueenRequest};
use rbee_jobs::{JobClient, Jobs, Policy};
use serde_json::{json, Value};
use std::sync::Arc;

use super::hive_forwarder;

/// What the operations work with
#[derive(Clone)]
pub struct QueenState {
    /// Runtime registry for live hive/worker state
    pub hive_registry: Arc<TelemetryRegistry>,
    /// Chooses the worker of an inference
    pub scheduler: Arc<SimpleScheduler>,
    /// Client for the hives
    pub http: reqwest::Client,
}

impl QueenState {
    /// State around `hive_registry`
    pub fn new(hive_registry: Arc<TelemetryRegistry>) -> Self {
        let http = JobClient::http();
        let scheduler = Arc::new(SimpleScheduler::new(hive_registry.clone(), http.clone()));
        Self { hive_registry, scheduler, http }
    }
}

/// Start the job of an operation and return its id. Worker and model operations go to the hive that they name.
pub fn accept(jobs: &Jobs, state: &QueenState, request: QueenRequest) -> Result<String, JobError> {
    let state = state.clone();
    match request {
        QueenRequest::Status => {
            jobs.start(Policy::ToEnd, |ctx| async move {
                let workers = state.hive_registry.list_online_workers();
                if workers.is_empty() {
                    ctx.progress(
                        "No online workers found.\n\n\
                         Workers appear here once their hive is connected to the queen.\n\n\
                         To spawn a worker:\n\n  \
                         rbee worker spawn --model <model> --worker <cpu|cuda|metal>",
                    );
                }
                Ok(status(&workers))
            })
        }
        // Handled here and not by a hive: the queen chooses among the workers of all hives.
        QueenRequest::Infer { request, .. } => jobs.start(Policy::WhileWatched, |ctx| async move {
            let scheduled = state.scheduler.schedule(&request).await?;
            let (job, _in_flight) = state.scheduler.start(scheduled, request).await?;
            job.relay(&ctx).await
        }),
        QueenRequest::Hive { hive_id, operation } => jobs.start(Policy::ToEnd, |ctx| async move {
            let hive = hive_forwarder::hive_client(&hive_id, &state.hive_registry, state.http)?;
            hive.start(&operation).await?.relay(&ctx).await
        }),
    }
}

/// The running workers, one row each
fn status(workers: &[ProcessStats]) -> Vec<Value> {
    let row = |worker: &ProcessStats| {
        json!({
            "worker_id": format!("{}-{}", worker.group, worker.instance),
            "model": worker.model.as_deref().unwrap_or("unknown"),
            "device": worker.group,
            "port": worker.instance.parse::<u16>().unwrap_or(0),
            "status": if worker.gpu_util_pct == 0.0 { "idle" } else { "busy" },
            "gpu_util": format!("{:.1}%", worker.gpu_util_pct),
            "vram_mb": worker.vram_mb,
        })
    };
    workers.iter().map(row).collect()
}
