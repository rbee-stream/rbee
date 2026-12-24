//! Status command handler
//!
//! Show live status of all hives and workers from registry

use anyhow::Result;
use rbee_contract::QueenRequest;

use crate::job_client::submit_and_stream_job;

pub async fn handle_status(queen_url: &str) -> Result<()> {
    submit_and_stream_job(queen_url, QueenRequest::Status).await
}
