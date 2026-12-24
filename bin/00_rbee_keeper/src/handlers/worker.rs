//! Worker command handlers
//!
//! Rewritten to match model.rs pattern with catalog operations

use anyhow::Result;
use clap::Subcommand;
use rbee_contract::{Backend, HiveOperation, QueenRequest};

use crate::job_client::{hive_job_url, submit_and_stream_job};

#[derive(Subcommand)]
pub enum WorkerAction {
    /// List available workers from catalog server
    /// 
    /// Shows all workers that can be installed from the Hono catalog.
    /// These are workers that can be downloaded, built, and installed.
    #[command(visible_alias = "catalog")]
    Available,

    /// List installed worker binaries
    /// 
    /// Shows workers that have been downloaded and installed to ~/.cache/rbee/workers/
    #[command(visible_alias = "ls")]
    List,

    /// Show details of a specific worker
    /// 
    /// Shows details from either the catalog (if not installed) or from the
    /// installed workers directory (if installed).
    #[command(visible_alias = "show")]
    Get {
        /// Worker ID (e.g., "llm-worker-rbee-cpu")
        worker_id: String,
    },

    /// Download, build, and install a worker from catalog
    /// 
    /// This will:
    /// 1. Download PKGBUILD from catalog server
    /// 2. Build the worker binary
    /// 3. Install to ~/.cache/rbee/workers/
    #[command(visible_alias = "install")]
    Download {
        /// Worker ID from catalog (e.g., "llm-worker-rbee-cpu")
        worker_id: String,
    },

    /// Remove an installed worker binary
    /// 
    /// Removes the worker from ~/.cache/rbee/workers/
    #[command(visible_alias = "rm")]
    Remove {
        /// Worker ID to remove (e.g., "llm-worker-rbee-cpu")
        worker_id: String,
    },

    /// Spawn a worker process with a model
    /// 
    /// Starts a worker process that loads the specified model.
    /// The worker must already be installed.
    Spawn {
        /// Model to load
        #[arg(long)]
        model: String,
        /// Worker type (cpu, cuda, metal)
        #[arg(long)]
        worker: Backend,
        /// Device index
        #[arg(long, default_value = "0")]
        device: u32,
    },

    /// Worker process management (local ps on hive)
    #[command(subcommand)]
    Process(WorkerProcessAction),
}

#[derive(Subcommand)]
pub enum WorkerProcessAction {
    /// List worker processes (local ps)
    List,
    /// Get worker process details by PID
    Get { pid: u32 },
    /// Delete (kill) worker process by PID
    Delete { pid: u32 },
}

pub async fn handle_worker(hive_id: String, action: WorkerAction) -> Result<()> {
    let operation = match action {
        WorkerAction::Available => HiveOperation::WorkerCatalogList,
        WorkerAction::List => HiveOperation::WorkerListInstalled,
        WorkerAction::Get { worker_id } => HiveOperation::WorkerInstalledGet { worker_id },
        WorkerAction::Download { worker_id } => HiveOperation::WorkerInstall { worker_id },
        WorkerAction::Remove { worker_id } => HiveOperation::WorkerRemove { worker_id },
        WorkerAction::Spawn { model, worker, device } => {
            HiveOperation::WorkerSpawn { model, worker: Some(worker), device: Some(device) }
        }
        WorkerAction::Process(WorkerProcessAction::List) => HiveOperation::WorkerProcessList,
        WorkerAction::Process(WorkerProcessAction::Get { pid }) => HiveOperation::WorkerProcessGet { pid },
        WorkerAction::Process(WorkerProcessAction::Delete { pid }) => HiveOperation::WorkerProcessDelete { pid },
    };

    // Through the queen when it runs (it knows remote hives), else straight to the hive
    let hive_url = hive_job_url(&hive_id).await;
    submit_and_stream_job(&hive_url, QueenRequest::Hive { hive_id, operation }).await
}
