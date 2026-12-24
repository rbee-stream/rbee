//! Inference command handler

use anyhow::Result;
use rbee_contract::{InferRequest, QueenRequest};

use crate::job_client::{queen_client, run_job};

pub async fn handle_infer(
    request: InferRequest,
    hive_id: Option<String>,
    worker_id: Option<String>,
    queen_url: &str,
) -> Result<()> {
    run_job(&queen_client(queen_url), QueenRequest::Infer { request, hive_id, worker_id }).await
}
