//! Worker command handlers
//!
//! Rewritten to match model.rs pattern with catalog operations

use anyhow::Result;
use clap::Subcommand;
use rbee_contract::{Backend, HiveOperation, QueenRequest};

use crate::job_client::{hive_operation_client, run_job};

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
    Installed,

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

    /// Start a worker with a model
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

    /// List the workers that the hive started, with their state
    #[command(visible_alias = "ls")]
    List,

    /// Stop a worker, or forget one that failed
    Stop {
        /// Worker from `rbee worker list` (e.g., "cuda0-7f3a")
        worker_id: String,
    },
}

pub async fn handle_worker(hive_id: String, action: WorkerAction) -> Result<()> {
    let operation = match action {
        WorkerAction::Available => HiveOperation::WorkerCatalogList,
        WorkerAction::Installed => HiveOperation::WorkerListInstalled,
        WorkerAction::Get { worker_id } => HiveOperation::WorkerInstalledGet { worker_id },
        WorkerAction::Download { worker_id } => HiveOperation::WorkerInstall { worker_id },
        WorkerAction::Remove { worker_id } => HiveOperation::WorkerRemove { worker_id },
        WorkerAction::Spawn { model, worker, device } => {
            HiveOperation::WorkerSpawn { model, worker: Some(worker), device: Some(device) }
        }
        WorkerAction::List => HiveOperation::WorkerList,
        WorkerAction::Stop { worker_id } => HiveOperation::WorkerStop { worker_id },
    };

    // Through the queen when it runs (it knows remote hives), else straight to the hive
    let client = hive_operation_client(&hive_id)?;
    run_job(&client, QueenRequest::Hive { hive_id, operation }).await
}
