//! Simple scheduler: least-busy worker that serves the requested model

use crate::types::ScheduleResult;
use crate::JobScheduler;
use queen_rbee_telemetry_registry::{InFlightGuard, TelemetryRegistry};
use rbee_contract::{ErrorCode, InferRequest, JobError, NoSingleModel, WorkerRequest};
use rbee_daemon::Peers;
use rbee_jobs::{ClientError, JobClient, RemoteJob};
use std::sync::Arc;
use std::time::Duration;

/// How long a worker may give no token before the request is abandoned
const IDLE_LIMIT: Duration = Duration::from_secs(120);

/// Picks the worker for a model with the fewest requests in flight (see
/// [`TelemetryRegistry::find_best_worker_for_model`]) and starts the inference on it.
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
        let ScheduleResult { hive_id, worker_id, worker_url, worker_port, .. } = scheduled;
        let in_flight = self.worker_registry.begin_request(&hive_id, &worker_port.to_string());
        let hive = self.worker_registry.get_hive(&hive_id);
        let worker = JobClient {
            http: self.http.clone(),
            base_url: worker_url,
            // A worker asks for the secret of its hive
            token: hive.and_then(|hive| self.hives.token_for(&hive.hostname)),
            name: format!("worker '{worker_id}' on hive '{hive_id}'"),
            update: format!("rbee worker --hive {hive_id} download llm-worker-rbee-<cpu|cuda|metal>, and start it again"),
            version: env!("CARGO_PKG_VERSION"),
        };
        let job = worker.start(&WorkerRequest::Infer(request)).await?;
        Ok((job.with_event_limit(IDLE_LIMIT), in_flight))
    }

    /// Base URL of a worker, using the host its hive was registered with
    fn worker_url(&self, hive_id: &str, port: u16) -> String {
        let host = self
            .worker_registry
            .get_hive(hive_id)
            .and_then(|hive| host_of(&hive.hostname))
            .unwrap_or_else(|| "localhost".to_string());
        format!("http://{}:{}", host, port)
    }
}

/// Host part of a hive address, which may be a full URL ("http://10.0.0.5:7835") or a bare host
fn host_of(address: &str) -> Option<String> {
    if let Ok(url) = url::Url::parse(address) {
        if let Some(host) = url.host_str() {
            return Some(host.to_string());
        }
    }
    let host = address.split(':').next().unwrap_or("").trim();
    (!host.is_empty()).then(|| host.to_string())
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

        // Hives report a worker's port as its "instance"
        let worker_port: u16 = worker.instance.parse().map_err(|_| {
            JobError::new(ErrorCode::Internal, format!("worker reported invalid port '{}'", worker.instance))
        })?;
        let worker_id = format!("{}-{}", worker.group, worker.instance);
        let worker_url = self.worker_url(&hive_id, worker_port);
        tracing::info!("Selected worker '{}' on hive '{}' at {} for '{}'", worker_id, hive_id, worker_url, model);

        Ok(ScheduleResult {
            hive_id,
            worker_id,
            worker_url,
            worker_port,
            model: worker.model.clone().unwrap_or_else(|| model.to_string()),
            device: worker.group.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_host_from_hive_address() {
        assert_eq!(host_of("http://10.0.0.5:7835").as_deref(), Some("10.0.0.5"));
        assert_eq!(host_of("http://gaming-pc:7835/").as_deref(), Some("gaming-pc"));
        assert_eq!(host_of("gaming-pc").as_deref(), Some("gaming-pc"));
        assert_eq!(host_of("gaming-pc:7835").as_deref(), Some("gaming-pc"));
        assert_eq!(host_of(""), None);
    }
}
