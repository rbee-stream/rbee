//! Inference command handler

use anyhow::Result;
use rbee_contract::{InferRequest, QueenRequest};

use crate::job_client::run_on_queen;

pub async fn handle_infer(
    request: InferRequest,
    hive_id: Option<String>,
    worker_id: Option<String>,
) -> Result<()> {
    run_on_queen(QueenRequest::Infer { request, hive_id, worker_id }).await
}
