//! Starts the job of each operation that `POST /v1/jobs` takes

use queen_rbee_scheduler::{JobScheduler, SimpleScheduler};
use queen_rbee_telemetry_registry::TelemetryRegistry;
use rbee_contract::{JobError, QueenRequest, WorkerInfo};
use rbee_daemon::Peers;
use rbee_jobs::{JobClient, Jobs, Policy};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

use crate::{hive_forwarder, HiveSubscriber};

/// What the operations work with
#[derive(Clone)]
pub struct QueenState {
    /// Runtime registry for live hive/worker state
    pub(crate) hive_registry: Arc<TelemetryRegistry>,
    /// Keeps that registry up to date
    pub(crate) subscriber: HiveSubscriber,
    /// Chooses the worker of an inference
    pub(crate) scheduler: Arc<SimpleScheduler>,
    /// Client for the hives
    pub(crate) http: reqwest::Client,
    /// The secrets of the hives
    pub(crate) hives: Peers,
    /// Fires when the queen must stop
    pub(crate) stopping: CancellationToken,
}

impl QueenState {
    /// State around `hive_registry`
    pub fn new(hive_registry: Arc<TelemetryRegistry>, hives: Peers, stopping: CancellationToken) -> Self {
        let http = JobClient::http();
        let scheduler = Arc::new(SimpleScheduler::new(hive_registry.clone(), http.clone(), hives.clone()));
        let subscriber = HiveSubscriber::new(http.clone(), hives.clone(), hive_registry.clone());
        Self { hive_registry, subscriber, scheduler, http, hives, stopping }
    }

    /// The workers of all connected hives, with the name of their hive
    pub(crate) fn workers(&self) -> Vec<(String, WorkerInfo)> {
        let hives = self.hive_registry.online().borrow().clone();
        hives.into_iter().flat_map(|(hive, snapshot)| snapshot.workers.into_iter().map(move |w| (hive.clone(), w))).collect()
    }
}

/// Start the job of an operation and return its id. Worker and model operations go to the hive that they name.
pub(crate) fn accept(jobs: &Jobs, state: &QueenState, request: QueenRequest) -> Result<String, JobError> {
    let state = state.clone();
    match request {
        QueenRequest::Status => {
            jobs.start(Policy::ToEnd, |ctx| async move {
                let workers = state.workers();
                if workers.is_empty() {
                    ctx.progress(
                        "No workers found.\n\n\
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
            let hive = hive_forwarder::hive_client(&hive_id, &state.hive_registry, &state.hives, state.http)?;
            hive.start(&operation).await?.outliving_a_stop().relay(&ctx).await
        }),
    }
}

/// The workers, one row each
fn status(workers: &[(String, WorkerInfo)]) -> Vec<Value> {
    let row = |(hive, worker): &(String, WorkerInfo)| {
        json!({
            "hive": hive,
            "worker_id": worker.id,
            "model": worker.model,
            "device": format!("{}:{}", worker.backend, worker.device),
            "state": worker.state,
            "active": worker.active,
        })
    };
    workers.iter().map(row).collect()
}
