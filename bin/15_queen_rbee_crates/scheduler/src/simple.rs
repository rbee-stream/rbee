//! Simple scheduler: least-busy worker that serves the requested model

use crate::types::ScheduleResult;
use crate::JobScheduler;
use rbee_contract::{
    resolve, ErrorCode, HiveOperation, InferRequest, JobError, MachineState, MachineStatus, NoSingleModel,
    QueenSnapshot, WorkerInfo, WorkerState,
};
use rbee_jobs::{ClientError, JobClient, RemoteJob};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Requests of this queen that a worker serves now. A hive tells its count only later.
type InFlight = Arc<Mutex<HashMap<ScheduleResult, u32>>>;

/// Picks the worker for a model with the fewest requests in flight and starts the inference on it, through its hive.
#[derive(Default)]
pub struct SimpleScheduler {
    in_flight: InFlight,
}

/// Decrements a worker's in-flight count when dropped
pub struct InFlightGuard {
    worker: ScheduleResult,
    in_flight: InFlight,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let mut map = self.in_flight.lock().unwrap();
        if let Some(n) = map.get_mut(&self.worker) {
            *n -= 1;
            if *n == 0 {
                map.remove(&self.worker);
            }
        }
    }
}

impl SimpleScheduler {
    /// Start the request on the scheduled worker; `hive` is that of its machine. The worker counts as busy while the
    /// guard lives.
    pub async fn start(
        &self,
        hive: &JobClient,
        scheduled: ScheduleResult,
        request: InferRequest,
    ) -> Result<(RemoteJob, InFlightGuard), ClientError> {
        let worker_id = scheduled.worker_id.clone();
        let in_flight = self.begin_request(scheduled);
        let job = hive.start(&HiveOperation::Infer { worker_id, request }).await?;
        Ok((job, in_flight))
    }

    /// Count a request against a worker until the returned guard is dropped
    fn begin_request(&self, worker: ScheduleResult) -> InFlightGuard {
        *self.in_flight.lock().unwrap().entry(worker.clone()).or_insert(0) += 1;
        InFlightGuard { worker, in_flight: self.in_flight.clone() }
    }

    /// Pick the ready worker with the fewest requests that serves the model `query` means.
    fn best(&self, machines: &[MachineStatus], query: &str) -> Result<ScheduleResult, NoSingleModel> {
        let ready: Vec<(ScheduleResult, &WorkerInfo)> = machines
            .iter()
            .filter_map(|machine| match &machine.state {
                MachineState::Online { snapshot, .. } => Some((&machine.name, &snapshot.workers)),
                MachineState::Connecting | MachineState::Offline { .. } => None,
            })
            .flat_map(|(machine, workers)| workers.iter().map(move |worker| (machine, worker)))
            .filter(|(_, worker)| worker.state == WorkerState::Ready)
            .map(|(machine, worker)| {
                (ScheduleResult { machine: machine.clone(), worker_id: worker.id.clone() }, worker)
            })
            .collect();
        let model = resolve(query, ready.iter().map(|(_, worker)| worker.model.as_str()))?;
        let in_flight = self.in_flight.lock().unwrap();
        ready
            .iter()
            .filter(|(_, worker)| worker.model == model)
            .min_by_key(|(key, worker)| in_flight.get(key).copied().unwrap_or(0).max(worker.active))
            .map(|(key, _)| key.clone())
            .ok_or(NoSingleModel::NotFound)
    }
}

/// The machines that can not serve now, each with the reason
fn unreachable(machines: &[MachineStatus]) -> Vec<String> {
    let tell = |machine: &MachineStatus| match &machine.state {
        MachineState::Online { .. } => None,
        MachineState::Connecting => Some(format!("{} (connecting)", machine.name)),
        MachineState::Offline { reason } => Some(format!("{} ({reason})", machine.name)),
    };
    machines.iter().filter_map(tell).collect()
}

#[async_trait::async_trait]
impl JobScheduler for SimpleScheduler {
    async fn schedule(
        &self,
        QueenSnapshot { machines }: &QueenSnapshot,
        request: &InferRequest,
    ) -> Result<ScheduleResult, JobError> {
        let model = &request.model;
        let scheduled = self.best(machines, model).map_err(|error| match error {
            NoSingleModel::NotFound => {
                let mut message = format!("No worker is ready for model '{model}'.");
                let unreachable = unreachable(machines);
                if !unreachable.is_empty() {
                    message += &format!(" Machines that are not connected: {}", unreachable.join(", "));
                }
                JobError::new(ErrorCode::NotFound, message)
            }
            NoSingleModel::Several(files) => JobError::new(
                ErrorCode::InvalidRequest,
                format!("Workers serve several files of '{model}'. Ask for one of: {}", files.join(", ")),
            ),
        })?;
        tracing::info!("Selected worker '{}' on '{}' for '{model}'", scheduled.worker_id, scheduled.machine);
        Ok(scheduled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbee_contract::{Backend, HiveSnapshot, Input, MachineSource, Sampling, WorkerKind};

    fn worker(id: &str, model: &str, active: u32) -> WorkerInfo {
        WorkerInfo {
            id: id.into(),
            kind: WorkerKind::Llm,
            backend: Backend::Cpu,
            device: 0,
            model: model.into(),
            state: WorkerState::Ready,
            active,
            job_id: None,
            reason: None,
        }
    }

    fn machine(name: &str, state: MachineState) -> MachineStatus {
        MachineStatus { name: name.into(), url: Some("http://gpu".into()), source: MachineSource::File, state }
    }

    fn online(name: &str, workers: Vec<WorkerInfo>) -> MachineStatus {
        let snapshot = HiveSnapshot { devices: vec![], workers };
        machine(name, MachineState::Online { version: "0.2.0".into(), snapshot })
    }

    fn found(machine: &str, worker_id: &str) -> ScheduleResult {
        ScheduleResult { machine: machine.into(), worker_id: worker_id.into() }
    }

    #[test]
    fn the_best_worker_has_the_fewest_requests() {
        // Ids are unique only within a machine.
        let machines = [
            online("a", vec![worker("w", "llama", 0), worker("x", "other", 0)]),
            online("b", vec![worker("w", "llama", 1)]),
        ];
        let scheduler = SimpleScheduler::default();
        assert_eq!(scheduler.best(&machines, "llama"), Ok(found("a", "w")));
        // Ours, of which the hive did not tell yet
        let requests = [scheduler.begin_request(found("a", "w")), scheduler.begin_request(found("a", "w"))];
        assert_eq!(scheduler.best(&machines, "llama"), Ok(found("b", "w")));
        drop(requests);
        assert_eq!(scheduler.best(&machines, "llama"), Ok(found("a", "w")));
        assert_eq!(scheduler.best(&machines, "missing"), Err(NoSingleModel::NotFound));
    }

    #[test]
    fn only_a_ready_worker_is_found() {
        for state in [WorkerState::Starting, WorkerState::Stopping, WorkerState::Failed] {
            let machines = [online("a", vec![WorkerInfo { state, ..worker("w", "llama", 0) }])];
            let best = SimpleScheduler::default().best(&machines, "llama");
            assert_eq!(best, Err(NoSingleModel::NotFound), "{state:?}");
        }
    }

    #[test]
    fn a_repository_finds_the_worker_of_its_only_running_file() {
        let q4 = online("a", vec![worker("w", "org/repo:q4.gguf", 0), worker("x", "org/repo:q4.gguf", 0)]);
        let scheduler = SimpleScheduler::default();
        assert!(scheduler.best(&[q4.clone()], "org/repo").is_ok());
        assert!(scheduler.best(&[q4.clone()], "hf:org/repo:q4.gguf").is_ok());

        let machines = [q4, online("b", vec![worker("w", "org/repo:q8.gguf", 0)])];
        let files = vec!["org/repo:q4.gguf".to_string(), "org/repo:q8.gguf".to_string()];
        assert_eq!(scheduler.best(&machines, "org/repo"), Err(NoSingleModel::Several(files)));
        assert_eq!(scheduler.best(&machines, "org/repo:q8.gguf"), Ok(found("b", "w")));
    }

    #[tokio::test]
    async fn an_inference_without_a_worker_names_the_machines_that_are_not_connected() {
        let machines = vec![
            online("a", vec![]),
            machine("b", MachineState::Connecting),
            machine("c", MachineState::Offline { reason: "refused the token".into() }),
        ];
        let request = InferRequest {
            model: "llama".into(),
            input: Input::Prompt { prompt: "Hi".into() },
            sampling: Sampling::default(),
        };
        let error = SimpleScheduler::default().schedule(&QueenSnapshot { machines }, &request).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        assert!(error.message.ends_with("not connected: b (connecting), c (refused the token)"), "{error}");
    }
}
