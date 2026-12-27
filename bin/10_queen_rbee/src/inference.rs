//! The one way from a request to an answer: choose a worker, ask it through its hive, and try another one when it fails
//! before its first token

use crate::machines::{snapshot, Known, KnownMachines};
use crate::placement::{choose, Excluded, InFlight, NoWorker, Target, Want};
use crate::Machines;
use rbee_contract::{HiveOperation, InferReport, InferRequest, JobEvent, MachineState};
use rbee_jobs::ClientError;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

/// How many workers a request is sent to before it fails
const MAX_WORKERS: usize = 3;
/// How long a request waits for a machine that is not connected but can have come up just now
const COMES_UP: Duration = Duration::from_secs(3);

/// What the queen works with
#[derive(Clone)]
pub struct QueenState {
    pub(crate) machines: Machines,
    in_flight: Arc<Mutex<InFlight>>,
    /// Fires when the queen must stop
    pub(crate) stopping: CancellationToken,
}

/// Counts as a request of its worker while it lives
struct Slot {
    worker: Target,
    in_flight: Arc<Mutex<InFlight>>,
}

fn lock(in_flight: &Mutex<InFlight>) -> MutexGuard<'_, InFlight> {
    in_flight.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut in_flight = lock(&self.in_flight);
        if let Some(count) = in_flight.get_mut(&self.worker) {
            *count -= 1;
            if *count == 0 {
                in_flight.remove(&self.worker);
            }
        }
    }
}

impl QueenState {
    pub fn new(machines: Machines, stopping: CancellationToken) -> Self {
        Self { machines, in_flight: Arc::default(), stopping }
    }

    /// Let a worker answer, one of the machine `machine` or with the id `worker` when these are given. `on_event` gets
    /// the text of the answer as it is generated, and what the hive tells of its progress before that.
    ///
    /// Returns only after the work has ended, also when `cancel` fires. So do not drop it before.
    pub(crate) async fn infer(
        &self,
        request: InferRequest,
        machine: Option<&str>,
        worker: Option<&str>,
        cancel: &CancellationToken,
        mut on_event: impl FnMut(JobEvent),
    ) -> Result<InferReport, ClientError> {
        let model = request.model.clone();
        let want = Want { model: &model, machine, worker };
        let mut excluded = Excluded::default();
        let mut failure = None;
        if cancel.run_until_cancelled(self.wait_for_machines(want)).await.is_none() {
            return Err(ClientError::Cancelled);
        }
        for _ in 0..MAX_WORKERS {
            let slot = match self.reserve(want, &excluded) {
                Ok(slot) => slot,
                Err(none) => return Err(failure.unwrap_or_else(|| ClientError::Failed(none.error(want)))),
            };
            let Target { machine, worker } = &slot.worker;
            tracing::info!("Worker '{worker}' on '{machine}' gets a request for '{model}'");
            let mut answers = false;
            let pass_on = |event| {
                answers |= matches!(event, JobEvent::Token { .. });
                if matches!(event, JobEvent::Token { .. } | JobEvent::Progress { .. }) {
                    on_event(event);
                }
            };
            let error = match self.ask(&slot.worker, request.clone(), cancel, pass_on).await {
                Ok(report) => return Ok(report),
                Err(error) => error,
            };
            if answers || cancel.is_cancelled() || !error.code().retry_elsewhere() {
                return Err(error);
            }
            tracing::warn!("Worker '{worker}' on '{machine}' did not answer: {error}");
            match error {
                // Told by the hive, about this worker
                ClientError::Failed(_) => excluded.workers.push(slot.worker.clone()),
                // The hive itself can not be used, so none of its workers can.
                _ => excluded.machines.push(machine.clone()),
            }
            failure = Some(error);
        }
        Err(failure.expect("a worker was tried"))
    }

    /// When no worker can be chosen, look whether that is so because the queen does not know yet that a hive runs.
    async fn wait_for_machines(&self, want: Want<'_>) {
        let refusal = |known: &KnownMachines| {
            choose(&snapshot(known).machines, &InFlight::new(), want, &Excluded::default()).err()
        };
        let mut machines = self.machines.watch();
        let now = refusal(&machines.borrow_and_update());
        if let None | Some(NoWorker::Loading | NoWorker::Several(_)) = now {
            return;
        }
        self.machines.look_again().await;
        // One without an address does not run: the list was read just now.
        let can_come_up = |Known { machine, state }: &Known| {
            want.machine.is_none_or(|name| name == machine.name)
                && machine.address.is_ok()
                && !matches!(state, MachineState::Online { .. })
        };
        let waits = |known: &KnownMachines| {
            matches!(refusal(known), Some(NoWorker::Offline(_))) && known.values().any(can_come_up)
        };
        let _ = timeout(COMES_UP, machines.wait_for(|known| !waits(known))).await;
    }

    /// Choose a worker and count the request, so that the next one sees it.
    fn reserve(&self, want: Want, excluded: &Excluded) -> Result<Slot, NoWorker> {
        let mut in_flight = lock(&self.in_flight);
        let worker = choose(&self.machines.snapshot().machines, &in_flight, want, excluded)?;
        *in_flight.entry(worker.clone()).or_default() += 1;
        Ok(Slot { worker, in_flight: self.in_flight.clone() })
    }

    async fn ask(
        &self,
        Target { machine, worker }: &Target,
        request: InferRequest,
        cancel: &CancellationToken,
        on_event: impl FnMut(JobEvent),
    ) -> Result<InferReport, ClientError> {
        let hive = self.machines.client(machine).map_err(ClientError::Failed)?;
        let job = hive.start(&HiveOperation::Infer { worker_id: worker.clone(), request }).await?;
        job.finish_unless(cancel.cancelled(), on_event).await
    }
}
