use crate::{Backend, InferRequest, WorkerInfo};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum HiveOperation {
    ModelDownload {
        /// "org/repo" or "org/repo:file.gguf"
        model: String,
    },
    ModelList,
    ModelGet {
        id: String,
    },
    ModelDelete {
        id: String,
    },
    /// Without `worker` the hive chooses the backend; without `device` it takes the first of that backend. The worker
    /// runs until `worker_stop`: the hive starts it again when it starts itself.
    WorkerSpawn {
        model: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        worker: Option<Backend>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<u32>,
    },
    WorkerList,
    /// Also takes a worker that failed off the list.
    WorkerStop {
        worker_id: String,
    },
    Infer {
        worker_id: String,
        request: InferRequest,
    },
    WorkerInstall {
        worker_id: String,
    },
    WorkerListInstalled,
    WorkerInstalledGet {
        worker_id: String,
    },
    WorkerRemove {
        worker_id: String,
    },
    WorkerCatalogList,
    WorkerCatalogGet {
        worker_id: String,
    },
}

/// Result of `model_list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct ModelList {
    pub models: Vec<ModelInfo>,
}

/// Result of `model_download` and `model_get`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    /// Bytes
    pub size: u64,
    pub state: ModelState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", specta(optional))]
    pub percent: Option<f32>,
    /// The job that downloads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", specta(optional))]
    pub job_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum ModelState {
    Ready,
    Downloading,
}

/// Result of `worker_spawn`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct WorkerSpawned {
    pub worker_id: String,
}

/// Result of `worker_list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct WorkerList {
    pub workers: Vec<WorkerInfo>,
}

/// Result of `worker_list_installed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct InstalledWorkers {
    pub workers: Vec<InstalledWorker>,
}

/// Result of `worker_installed_get`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct InstalledWorker {
    pub id: String,
    pub name: String,
    /// "Cpu", "Cuda", "Metal" or "Rocm"
    pub worker_type: String,
    /// "Linux", "MacOS" or "Windows"
    pub platform: String,
    pub version: String,
    /// Bytes
    pub size: u64,
    pub path: String,
    /// RFC 3339
    pub added_at: String,
}

/// Result of `worker_catalog_list`. `worker_catalog_get` gives the catalog's own answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct CatalogWorkers {
    pub workers: Vec<CatalogWorker>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct CatalogWorker {
    pub id: String,
    pub name: String,
    pub platforms: String,
    pub description: String,
}
