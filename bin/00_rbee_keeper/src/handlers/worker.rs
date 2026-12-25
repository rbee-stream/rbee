//! The commands for workers

use anyhow::Result;
use clap::Subcommand;
use rbee_contract::{Backend, HiveOperation};

use crate::job_client::run_on_hive;

#[derive(Subcommand)]
pub enum WorkerAction {
    /// List the worker programs that the hive downloaded
    Installed,

    /// Download the worker program for a backend. A start of a worker does this too
    Install {
        /// cpu, cuda or metal
        backend: Backend,
    },

    /// Remove a worker program that the hive downloaded
    #[command(visible_alias = "rm")]
    Remove {
        /// cpu, cuda or metal
        backend: Backend,
    },

    /// Start a worker with a model
    Spawn {
        /// Model to load
        #[arg(long)]
        model: String,
        /// cpu, cuda or metal (default: the hive chooses the best one that this machine can run)
        #[arg(long)]
        worker: Option<Backend>,
        /// Number of the device among those of its backend (default: the first that can run it)
        #[arg(long)]
        device: Option<u32>,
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
        WorkerAction::Installed => HiveOperation::WorkerListInstalled,
        WorkerAction::Install { backend } => HiveOperation::WorkerInstall { backend },
        WorkerAction::Remove { backend } => HiveOperation::WorkerRemove { backend },
        WorkerAction::Spawn { model, worker, device } => HiveOperation::WorkerSpawn { model, worker, device },
        WorkerAction::List => HiveOperation::WorkerList,
        WorkerAction::Stop { worker_id } => HiveOperation::WorkerStop { worker_id },
    };

    run_on_hive(&hive_id, operation).await
}
