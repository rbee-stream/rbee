//! Job routing and operation dispatch for rbee-hive
//!
//! Mirrors queen-rbee pattern for consistency
//!
//! This module handles:
//! - Parsing operation payloads into a typed HiveOperation
//! - Routing operations to appropriate handlers (operations module)
//! - Job lifecycle management (create, register, execute)

use anyhow::Result;
use job_server::JobRegistry;
use observability_narration_core::n;
use rbee_contract::HiveOperation;
use rbee_hive::operations::{model, worker};
use rbee_hive_model_catalog::ModelCatalog;
use rbee_hive_model_provisioner::ModelProvisioner;
use rbee_hive_worker_catalog::WorkerCatalog;
use serde::Deserialize;
use std::sync::Arc;

/// State required for job routing and execution
#[derive(Clone)]
pub struct JobState {
    pub registry: Arc<JobRegistry<String>>,
    pub model_catalog: Arc<ModelCatalog>,
    pub model_provisioner: Arc<ModelProvisioner>,
    pub worker_catalog: Arc<WorkerCatalog>,
    pub port_assigner: port_assigner::PortAssigner, // Dynamic port allocation
}

/// Create a new job and store its payload
///
/// Server generates job_id, stores payload for deferred execution
pub fn create_job(registry: Arc<JobRegistry<String>>, payload: serde_json::Value) -> String {
    // ============================================================
    // BUG FIX: | Missing SSE channel creation
    // ============================================================
    // SUSPICION:
    // - mentioned "Job channel not found" error
    // - Suspected it was pre-existing, but refactoring changed create_job()
    //
    // INVESTIGATION:
    // - Compared job_router_old.rs (line 62) with new job_router.rs
    // - Found sse_sink::create_job_channel() call was DELETED
    // - Old version: Lines 54-67 had channel creation
    // - New version: Lines 35-39 missing channel creation
    // - Checked queen-rbee/src/job_router.rs - it DOES create channels (line 62)
    //
    // ROOT CAUSE:
    // - refactoring simplified create_job() signature
    // - Changed from async fn returning Result<JobResponse> to sync fn returning String
    // - Accidentally deleted the sse_sink::create_job_channel() call (line 62 old version)
    // - Without channel creation, sse_sink::take_job_receiver() returns None
    // - This triggers "Job channel not found" error in http/jobs.rs line 130
    //
    // FIX:
    // - Restored the missing sse_sink::create_job_channel() call
    // - Used 10000 buffer size increased for high-volume ops like cargo build)
    // - Placed AFTER set_payload() to match original order
    //
    // TESTING:
    // - cargo build --bin rbee-hive (compilation check)
    // - ./rbee model ls (should show models, not "Job channel not found")
    // - ./rbee model remove (should work without SSE errors)
    // - ./rbee worker install --name llama-cli (high-volume narration test)
    // ============================================================
    
    let job_id = registry.create_job();
    registry.set_payload(&job_id, payload);
    
    // Restore SSE channel creation (accidentally removed by TEAM-388)
    // 10000 buffer for high-volume operations (cargo build produces many messages)
    observability_narration_core::sse_sink::create_job_channel(job_id.clone(), 10000);
    
    n!("job_create", "Job {} created, waiting for client connection", job_id);
    
    job_id
}

/// Execute a job and stream results via SSE
///
/// Mirrors queen-rbee pattern
/// Called by HTTP layer when client connects to SSE stream.
pub async fn execute_job(
    job_id: String,
    state: JobState,
) -> impl futures::stream::Stream<Item = String> {
    let registry = state.registry.clone();
    let state_clone = state.clone();

    job_server::execute_and_stream(
        job_id,
        registry.clone(),
        move |job_id, payload| route_operation(job_id, payload, state_clone.clone()),
        None,
    )
    .await
}

/// Internal: Route operation to appropriate handler
///
/// Parse payload and dispatch to worker/model handlers
/// Context now injected by job-server, no manual setup needed!
/// Delegates to modular operation handlers
async fn route_operation(
    job_id: String,
    payload: serde_json::Value,
    state: JobState,
) -> Result<()> {
    let operation =
        HiveOperation::deserialize(&payload).map_err(|e| anyhow::anyhow!("Failed to parse operation: {}", e))?;

    n!("route_job", "Executing operation: {}", payload["operation"].as_str().unwrap_or_default());

    let JobState { registry, model_catalog: models, model_provisioner: provisioner, worker_catalog: workers, port_assigner } =
        state;
    let cancel = || registry.get_cancellation_token(&job_id).unwrap_or_default();

    match operation {
        HiveOperation::ModelDownload { model } => {
            model::download(&model, &models, &provisioner, &job_id, cancel()).await
        }
        HiveOperation::ModelList => model::list(&models, &job_id),
        HiveOperation::ModelGet { id } => model::get(&id, &models, &job_id),
        HiveOperation::ModelDelete { id } => model::delete(&id, &models),
        HiveOperation::WorkerSpawn { model, worker, device } => {
            worker::spawn(&model, worker, device, workers, &models, &port_assigner, &job_id, cancel()).await
        }
        HiveOperation::WorkerProcessList => worker::process_list().await,
        HiveOperation::WorkerProcessGet { pid } => worker::process_get(pid).await,
        HiveOperation::WorkerProcessDelete { pid } => worker::process_delete(pid).await,
        HiveOperation::WorkerInstall { worker_id } => worker::install(worker_id, workers, cancel()).await,
        HiveOperation::WorkerListInstalled => worker::list_installed(&workers),
        HiveOperation::WorkerInstalledGet { worker_id } => worker::installed_get(&worker_id, &workers),
        HiveOperation::WorkerRemove { worker_id } => worker::remove(&worker_id, &workers),
        HiveOperation::WorkerCatalogList => worker::catalog_list().await,
        HiveOperation::WorkerCatalogGet { worker_id } => worker::catalog_get(&worker_id).await,
    }
}
