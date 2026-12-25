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
    HiveOperation, InstalledWorker, InstalledWorkers, ModelInfo, ModelList, ModelState, WorkerList, WorkerSpawned,
};
pub use infer::{ChatMessage, Finish, InferReport, InferRequest, Input, Sampling};
pub use job::{ErrorCode, JobAccepted, JobError, JobEvent, PROTOCOL};
pub use model_id::{resolve, InvalidModelId, ModelId, NoSingleModel};
pub use queen::QueenRequest;
pub use state::{
    Capabilities, Device, DeviceType, HiveSnapshot, MachineSource, MachineState, MachineStatus, QueenSnapshot, WorkerInfo,
    WorkerState,
};
pub use worker::{
    worker_version, Backend, Build, UnknownBackend, WorkerHealth, WorkerKind, WorkerRequest, EXIT_PORT_TAKEN,
    RELEASED_BUILDS, SUPPORTED_ARCHITECTURES, SUPPORTED_PRETOKENIZERS, SUPPORTED_TOKENIZERS,
};
