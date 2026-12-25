use crate::{Backend, InferRequest, WorkerInfo, WorkerKind};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum HiveOperation {
    /// The answer to a request for a model that is being downloaded is the job that does it.
    ModelDownload {
        /// "org/repo" or "org/repo:file.gguf"
        model: String,
    },
    ModelList,
    /// Also ends a download, and removes what is left of one.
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
        /// Most tokens of a prompt and its answer together. By default 8192, and never more than the model was made for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context: Option<u32>,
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
    /// `worker_spawn` does this too, when it needs to.
    WorkerInstall {
        backend: Backend,
    },
    WorkerListInstalled,
    WorkerRemove {
        backend: Backend,
    },
}

/// Result of `model_list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct ModelList {
    pub models: Vec<ModelInfo>,
}

/// Result of `model_download`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct ModelInfo {
    /// "org/repo:file.gguf". A download has only "org/repo" while its file is being chosen.
    pub id: String,
    pub name: String,
    /// Bytes, also of a download when it is complete. 0 while that is not known.
    pub size: u64,
    pub state: ModelState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", specta(optional))]
    pub percent: Option<f32>,
    /// The job that downloads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", specta(optional))]
    pub job_id: Option<String>,
    /// Ids of the workers that serve it
    pub used_by: Vec<String>,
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

/// Result of `worker_install`: a worker program that this hive can start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct InstalledWorker {
    pub kind: WorkerKind,
    pub backend: Backend,
    /// That of the hive
    pub version: String,
    /// Bytes
    pub size: u64,
    pub path: String,
}
