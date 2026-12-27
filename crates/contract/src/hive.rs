use crate::{Backend, InferRequest, WorkerInfo, WorkerKind};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum HiveOperation {
    /// Download a model. For one that is being downloaded the answer is the job that does it.
    ModelDownload {
        /// "org/repo" or "org/repo:file.gguf"
        model: String,
    },
    /// The models on the machine, also those that are being downloaded and the parts that are left of downloads
    ModelList,
    /// Delete a model. Also ends a download, and removes what is left of one.
    ModelDelete {
        id: String,
    },
    /// Start a worker with a model that is on the machine. Without `worker` the hive chooses the backend; without
    /// `device` it takes the first of that backend that can run it. The hive keeps the worker until
    /// `worker_stop`, also when it starts again itself. One without requests falls asleep, as `RBEE_SLEEP_AFTER` says.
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
    /// The workers that the hive started
    WorkerList,
    /// Stop a worker. Also takes one that failed off the list.
    WorkerStop {
        worker_id: String,
    },
    /// Let a worker answer. The text comes in `token` events.
    Infer {
        worker_id: String,
        request: InferRequest,
    },
    /// Download the worker program for a backend. `worker_spawn` does this too, when it needs to.
    WorkerInstall {
        backend: Backend,
    },
    /// The worker programs that the hive downloaded
    WorkerListInstalled,
    /// Delete a worker program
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
    /// How much of it is here, unless it is ready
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
    /// A part is here, and nobody downloads the rest. `model_download` goes on after it.
    Partial,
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
