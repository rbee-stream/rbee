//! Starts the job of each operation that `POST /v1/jobs` takes

use queen_rbee_scheduler::{InFlightGuard, JobScheduler, ScheduleResult, SimpleScheduler};
use rbee_contract::{InferRequest, JobError, QueenRequest};
use rbee_jobs::{ClientError, Jobs, Policy, RemoteJob};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

use crate::Machines;

/// What the operations work with
#[derive(Clone)]
pub struct QueenState {
    pub(crate) machines: Machines,
    /// Chooses the worker of an inference
    scheduler: Arc<SimpleScheduler>,
    /// Fires when the queen must stop
    pub(crate) stopping: CancellationToken,
}

impl QueenState {
    pub fn new(machines: Machines, stopping: CancellationToken) -> Self {
        Self { machines, scheduler: Arc::default(), stopping }
    }

    /// The worker for an inference
    pub(crate) async fn schedule(&self, request: &InferRequest) -> Result<ScheduleResult, JobError> {
        self.scheduler.schedule(&self.machines.snapshot(), request).await
    }

    /// Start an inference on its worker, which counts as busy while the guard lives.
    pub(crate) async fn infer(
        &self,
        scheduled: ScheduleResult,
        request: InferRequest,
    ) -> Result<(RemoteJob, InFlightGuard), ClientError> {
        let hive = self.machines.followed_client(&scheduled.machine).map_err(ClientError::Failed)?;
        self.scheduler.start(&hive, scheduled, request).await
    }
}

/// Start the job of an operation and return its id. Worker and model operations go to the hive that they name.
pub(crate) fn accept(jobs: &Jobs, state: &QueenState, request: QueenRequest) -> Result<String, JobError> {
    let state = state.clone();
    match request {
        // Handled here and not by a hive: the queen chooses among the workers of all hives.
        QueenRequest::Infer { request, .. } => jobs.start(Policy::WhileWatched, |ctx| async move {
            let scheduled = state.schedule(&request).await?;
            let (job, _in_flight) = state.infer(scheduled, request).await?;
            job.relay(&ctx).await
        }),
        QueenRequest::Hive { hive_id, operation } => jobs.start(Policy::ToEnd, |ctx| async move {
            let hive = state.machines.client(&hive_id)?;
            hive.start(&operation).await?.outliving_a_stop().relay(&ctx).await
        }),
    }
}
