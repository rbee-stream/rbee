//! Status command handler
//!
//! Show live status of all hives and workers from registry

use anyhow::Result;
use rbee_contract::QueenRequest;

use crate::job_client::{queen_client, run_job};

pub async fn handle_status() -> Result<()> {
    run_job(&queen_client()?, QueenRequest::Status).await
}
