//! Operation implementation methods
//!

use super::*;

/// Target server for operation routing
///
/// Helps rbee-keeper determine which server to talk to
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetServer {
    /// Send to queen-rbee (http://localhost:7833/v1/jobs)
    Queen,
    /// Send to rbee-hive (http://localhost:7835/v1/jobs)
    Hive,
}

impl Operation {
    /// Get the operation name as a string (for logging/narration)
    pub fn name(&self) -> &'static str {
        match self {
            // Queen operations
            Operation::Status => "status",
            Operation::Infer { .. } => "infer",
            
            // Image generation operations
            Operation::ImageGeneration { .. } => "image_generation",
            Operation::ImageTransform { .. } => "image_transform",
            Operation::ImageInpaint { .. } => "image_inpaint",
            
            // Hive operations - Worker lifecycle
            Operation::WorkerCatalogList { .. } => "worker_catalog_list", // List available workers from catalog
            Operation::WorkerCatalogGet { .. } => "worker_catalog_get", // Get worker from catalog
            Operation::WorkerListInstalled { .. } => "worker_list_installed", // List installed workers
            Operation::WorkerInstalledGet { .. } => "worker_installed_get", // Get installed worker details
            Operation::WorkerInstall { .. } => "worker_install", // Worker binary installation
            Operation::WorkerRemove { .. } => "worker_remove",
            Operation::WorkerSpawn { .. } => "worker_spawn",
            Operation::WorkerProcessList { .. } => "worker_process_list",
            Operation::WorkerProcessGet { .. } => "worker_process_get",
            Operation::WorkerProcessDelete { .. } => "worker_process_delete",
            
            // Hive operations - Model management
            Operation::ModelDownload { .. } => "model_download",
            Operation::ModelList { .. } => "model_list",
            Operation::ModelGet { .. } => "model_get",
            Operation::ModelDelete { .. } => "model_delete",
        }
    }

    /// Get the hive_id if the operation targets a specific hive
    pub fn hive_id(&self) -> Option<&str> {
        match self {
            // Operations with hive_id in typed requests
            Operation::WorkerCatalogList(req) => Some(&req.hive_id), // List available workers
            Operation::WorkerCatalogGet(req) => Some(&req.hive_id), // Get worker from catalog
            Operation::WorkerListInstalled(req) => Some(&req.hive_id), // List installed workers
            Operation::WorkerInstalledGet(req) => Some(&req.hive_id), // Get installed worker
            Operation::WorkerInstall(req) => Some(&req.hive_id), // Worker binary installation
            Operation::WorkerRemove(req) => Some(&req.hive_id),
            Operation::WorkerSpawn(req) => Some(&req.hive_id),
            Operation::WorkerProcessList(req) => Some(&req.hive_id),
            Operation::WorkerProcessGet(req) => Some(&req.hive_id),
            Operation::WorkerProcessDelete(req) => Some(&req.hive_id),
            Operation::ModelDownload(req) => Some(&req.hive_id),
            Operation::ModelList(req) => Some(&req.hive_id),
            Operation::ModelGet(req) => Some(&req.hive_id),
            Operation::ModelDelete(req) => Some(&req.hive_id),
            Operation::Infer(req) => Some(&req.hive_id),
            
            // Image generation operations
            Operation::ImageGeneration(req) => Some(&req.hive_id),
            Operation::ImageTransform(req) => Some(&req.hive_id),
            Operation::ImageInpaint(req) => Some(&req.hive_id),
            
            // Operations without hive_id
            _ => None,
        }
    }

    /// Get the target server for this operation
    ///
    /// 
    /// **Architecture:**
    /// - rbee-keeper talks directly to BOTH queen AND hive (NO proxying)
    /// - Queen handles: Status, Infer (orchestration)
    /// - Hive handles: Worker/Model lifecycle operations
    ///
    /// **Queen Operations (http://localhost:7833/v1/jobs):**
    /// - Status - Query registries
    /// - Infer - Scheduling and routing to workers
    ///
    /// **Hive Operations (http://localhost:7835/v1/jobs):**
    /// - Worker process operations - Spawn/list/kill worker processes
    /// - Model operations - Download/manage models
    ///
    /// This method helps rbee-keeper determine which server to send the operation to.
    pub fn target_server(&self) -> TargetServer {
        match self {
            // Queen operations (orchestration)
            Operation::Status 
                | Operation::Infer(_)
                | Operation::ImageGeneration(_) // Image operations route through Queen
                | Operation::ImageTransform(_)
                | Operation::ImageInpaint(_) => TargetServer::Queen,
            
            // Hive operations (worker/model lifecycle)
            Operation::WorkerCatalogList(_) // List available workers from catalog
                | Operation::WorkerCatalogGet(_) // Get worker from catalog
                | Operation::WorkerListInstalled(_) // List installed workers
                | Operation::WorkerInstalledGet(_) // Get installed worker details
                | Operation::WorkerInstall(_) // Worker binary installation
                | Operation::WorkerRemove(_)
                | Operation::WorkerSpawn(_)
                | Operation::WorkerProcessList(_)
                | Operation::WorkerProcessGet(_)
                | Operation::WorkerProcessDelete(_)
                | Operation::ModelDownload(_)
                | Operation::ModelList(_)
                | Operation::ModelGet(_)
                | Operation::ModelDelete(_) => TargetServer::Hive,
        }
    }
}
