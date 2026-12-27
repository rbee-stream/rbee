//! Starts the job of an operation that `POST /v1/jobs` takes

use crate::QueenState;
use rbee_contract::{ErrorCode, JobError, JobEvent, QueenRequest};
use rbee_jobs::{JobCtx, Jobs, Policy};

/// Start the job of an operation and return its id.
pub(crate) fn accept(jobs: &Jobs, state: &QueenState, request: QueenRequest) -> Result<String, JobError> {
    let QueenRequest::Infer { request, hive_id, worker_id } = request else {
        let message = "The queen takes only the operation 'infer'. Send one for models or workers to the hive of the machine.";
        return Err(JobError::new(ErrorCode::InvalidRequest, message));
    };
    let state = state.clone();
    jobs.start(Policy::WhileWatched, |ctx| async move {
        Ok(state.infer(request, hive_id.as_deref(), worker_id.as_deref(), &ctx.cancel, |event| tell(&ctx, event)).await?)
    })
}

/// Tell in a job what an inference gives.
pub(crate) fn tell(job: &JobCtx, event: JobEvent) {
    match event {
        JobEvent::Token { text } => job.token(text),
        JobEvent::Progress { message, .. } => job.progress(message),
        _ => {}
    }
}
