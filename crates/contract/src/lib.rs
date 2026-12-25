//! Everything that crosses a process: requests, results, events and state.
//!
//! Each daemon accepts only its own request type: [`QueenRequest`], [`HiveOperation`], [`WorkerRequest`].

/// The queen listens on this port when nothing else is set.
pub const QUEEN_PORT: u16 = 7833;

/// The hive listens on this port when nothing else is set.
pub const HIVE_PORT: u16 = 7835;

/// Most tokens of a prompt and its answer together, when a worker is started without a number. Memory grows with it.
pub const DEFAULT_CONTEXT: usize = 8192;

/// What an answer gets when its request has no `max_tokens`, `temperature`, `top_p` or `top_k`. Help and docs name them.
pub const DEFAULT_MAX_TOKENS: u32 = 512;
pub const DEFAULT_TEMPERATURE: f32 = 0.7;
pub const DEFAULT_TOP_P: f32 = 0.9;
pub const DEFAULT_TOP_K: u32 = 50;

mod access;
mod gguf_file;
mod hive;
mod infer;
mod job;
mod model_id;
mod queen;
mod state;
mod worker;

pub use access::{AccessCode, PairCode, PairRequest, Paired, Refusal, RefusalCode};
pub use gguf_file::{choose_file, is_split_part, NoSingleFile, NOT_A_MODEL, PREFERRED_QUANTS};
pub use hive::{
    HiveOperation, InstalledWorker, InstalledWorkers, ModelInfo, ModelList, ModelState, WorkerList, WorkerSpawned,
};
pub use infer::{ChatMessage, Finish, InferReport, InferRequest, Input, Role, Sampling};
pub use job::{
    ErrorCode, JobAccepted, JobError, JobEvent, CANCEL_WAIT, PROTOCOL, PROTOCOL_HEADER, PULSE, VERSION_HEADER,
};
pub use model_id::{resolve, InvalidModelId, ModelId, NoSingleModel};
pub use queen::QueenRequest;
pub use state::{
    Capabilities, Device, DeviceType, HiveSnapshot, MachineSource, MachineState, MachineStatus, QueenSnapshot, WorkerInfo,
    WorkerState,
};
pub use worker::{
    worker_version, Backend, Build, UnknownBackend, WorkerHealth, WorkerKind, WorkerRequest, EXIT_PORT_TAKEN,
    LAST_ANSWER, RELEASED_BUILDS, SUPPORTED_ARCHITECTURES, SUPPORTED_PRETOKENIZERS, SUPPORTED_ROPE_SCALING,
    SUPPORTED_TENSOR_TYPES, SUPPORTED_TOKENIZERS,
};
