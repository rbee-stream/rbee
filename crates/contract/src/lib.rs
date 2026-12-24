//! Everything that crosses a process: requests, results, events and state.
//!
//! Each daemon accepts only its own request type: [`QueenRequest`], [`HiveOperation`], [`WorkerRequest`].

mod hive;
mod infer;
mod job;
mod model_id;
mod queen;
mod state;
mod worker;

pub use hive::{
    CatalogWorker, CatalogWorkers, HiveOperation, InstalledWorker, InstalledWorkers, ModelInfo, ModelList, ModelState,
    WorkerProcess, WorkerProcesses, WorkerSpawned,
};
pub use infer::{ChatMessage, Finish, InferReport, InferRequest, Input, Sampling};
pub use job::{ErrorCode, JobAccepted, JobError, JobEvent, PROTOCOL};
pub use model_id::{resolve, InvalidModelId, ModelId, NoSingleModel};
pub use queen::QueenRequest;
pub use state::{
    Capabilities, Device, DeviceType, HealthStatus, HiveEvent, HiveInfo, HiveReady, OperationalStatus, ProcessStats,
    QueenEvent,
};
pub use worker::{
    Backend, Build, UnknownBackend, WorkerHealth, WorkerKind, WorkerRequest, RELEASED_BUILDS, SUPPORTED_ARCHITECTURES,
};
