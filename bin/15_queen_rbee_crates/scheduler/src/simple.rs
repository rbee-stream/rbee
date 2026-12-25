//! Simple scheduler: least-busy worker that serves the requested model

use crate::types::ScheduleResult;
use crate::JobScheduler;
use queen_rbee_telemetry_registry::{InFlightGuard, TelemetryRegistry};
use rbee_contract::{ErrorCode, HiveOperation, InferRequest, JobError, NoSingleModel};
use rbee_daemon::Peers;
use rbee_jobs::{ClientError, JobClient, RemoteJob};
use std::sync::Arc;

/// Picks the worker for a model with the fewest requests in flight (see
/// [`TelemetryRegistry::find_best_worker_for_model`]) and starts the inference on it, through its hive.
pub struct SimpleScheduler {
    worker_registry: Arc<TelemetryRegistry>,
    http: reqwest::Client,
    hives: Peers,
}

impl SimpleScheduler {
    /// Create a new simple scheduler. `http` comes from [`JobClient::http`], `hives` has the secrets of the hives.
    pub fn new(worker_registry: Arc<TelemetryRegistry>, http: reqwest::Client, hives: Peers) -> Self {
        Self { worker_registry, http, hives }
    }

    /// Start the request on the scheduled worker. The worker counts as busy while the guard lives.
    pub async fn start(
        &self,
        scheduled: ScheduleResult,
        request: InferRequest,
    ) -> Result<(RemoteJob, InFlightGuard), ClientError> {
        let ScheduleResult { hive_id, hive_url, worker_id, .. } = scheduled;
        let in_flight = self.worker_registry.begin_request(&hive_id, &worker_id);
        let hive = JobClient {
            http: self.http.clone(),
            token: self.hives.token_for(&hive_url),
            base_url: hive_url,
            name: format!("hive '{hive_id}'"),
            update: format!("rbee hive install {hive_id}"),
            version: env!("CARGO_PKG_VERSION"),
        };
        let job = hive.start(&HiveOperation::Infer { worker_id, request }).await?;
        Ok((job, in_flight))
    }
}

#[async_trait::async_trait]
impl JobScheduler for SimpleScheduler {
    async fn schedule(&self, request: &InferRequest) -> Result<ScheduleResult, JobError> {
        let model = &request.model;
        let (hive_id, worker) = self.worker_registry.find_best_worker_for_model(model).map_err(|error| match error {
            NoSingleModel::NotFound => JobError::new(
                ErrorCode::NotFound,
                format!(
                    "No available worker found for model '{model}'. \
                     Make sure a worker is running and its hive is connected to the queen."
                ),
            ),
            NoSingleModel::Several(files) => JobError::new(
                ErrorCode::InvalidRequest,
                format!("Workers serve several files of '{model}'. Ask for one of: {}", files.join(", ")),
            ),
        })?;

        let hive_url = self.worker_registry.followed_url(&hive_id).ok_or_else(|| {
            JobError::new(ErrorCode::Unavailable, format!("Hive '{hive_id}' is no longer connected to the queen"))
        })?;
        tracing::info!("Selected worker '{}' on hive '{}' for '{}'", worker.id, hive_id, model);
        Ok(ScheduleResult { hive_id, hive_url, worker_id: worker.id, model: worker.model })
    }
}
