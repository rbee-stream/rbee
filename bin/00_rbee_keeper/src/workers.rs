//! The workers on a machine, and the worker programs, which its hive has

use anyhow::Result;
use rbee_contract::{Backend, HiveOperation, InstalledWorker, InstalledWorkers, WorkerList, WorkerSpawned};
use std::future::Future;

use crate::job::{self, hive_client};
use crate::Tell;

pub(crate) async fn list(machine: &str) -> Result<WorkerList> {
    job::result(&hive_client(machine)?, &HiveOperation::WorkerList).await
}

/// Start a worker. The start ends when `cancelled` completes. The hive chooses what is not given.
pub(crate) async fn spawn(
    machine: &str,
    model: String,
    worker: Option<Backend>,
    device: Option<u32>,
    context: Option<u32>,
    cancelled: impl Future<Output = ()>,
    tell: Tell<'_>,
) -> Result<WorkerSpawned> {
    let operation = HiveOperation::WorkerSpawn { model, worker, device, context };
    job::follow(&hive_client(machine)?, &operation, cancelled, tell).await
}

pub(crate) async fn stop(machine: &str, worker_id: String) -> Result<()> {
    job::result(&hive_client(machine)?, &HiveOperation::WorkerStop { worker_id }).await
}

/// The programs that the hive downloaded
pub(crate) async fn installed(machine: &str) -> Result<InstalledWorkers> {
    job::result(&hive_client(machine)?, &HiveOperation::WorkerListInstalled).await
}

/// Download the program for a backend. The download ends when `cancelled` completes.
pub(crate) async fn install(
    machine: &str,
    backend: Backend,
    cancelled: impl Future<Output = ()>,
    tell: Tell<'_>,
) -> Result<InstalledWorker> {
    job::follow(&hive_client(machine)?, &HiveOperation::WorkerInstall { backend }, cancelled, tell).await
}

pub(crate) async fn uninstall(machine: &str, backend: Backend) -> Result<()> {
    job::result(&hive_client(machine)?, &HiveOperation::WorkerRemove { backend }).await
}
