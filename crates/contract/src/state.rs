use crate::{Backend, InstalledWorker, ModelInfo, WorkerKind};
use serde::{Deserialize, Serialize};

/// Answer of a hive's `/v1/capabilities`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct Capabilities {
    pub devices: Vec<Device>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct Device {
    /// "GPU-0", "CPU-0"
    pub id: String,
    pub name: String,
    pub device_type: DeviceType,
    /// The kind of worker that runs on it
    pub backend: Backend,
    /// Its number among the devices of its backend
    pub index: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", specta(optional))]
    pub uuid: Option<String>,
    /// For a CPU this is the system's RAM.
    pub vram_gb: Option<u32>,
    /// "8.6", on NVIDIA GPUs
    pub compute_capability: Option<String>,
    /// Why no worker runs on it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", specta(optional))]
    pub obstacle: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum DeviceType {
    Gpu,
    Cpu,
}

/// What a hive sends on `/v1/state/stream`: all of it at first and after each change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct HiveSnapshot {
    pub devices: Vec<Device>,
    /// As `model_list` tells them
    pub models: Vec<ModelInfo>,
    pub workers: Vec<WorkerInfo>,
    /// The worker programs that the hive downloaded
    pub installed: Vec<InstalledWorker>,
}

/// A worker that a hive started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct WorkerInfo {
    /// "cuda0-7f3a"
    pub id: String,
    pub kind: WorkerKind,
    pub backend: Backend,
    /// Number of its device among those of its backend
    pub device: u32,
    /// Id of the model it serves
    pub model: String,
    pub state: WorkerState,
    /// It is ready, but has no process and uses no memory. The next request loads its model again and waits for that.
    #[serde(default)]
    pub asleep: bool,
    /// Answers it works on, also those that wait for their turn
    pub active: u32,
    /// The job that starts it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", specta(optional))]
    pub job_id: Option<String>,
    /// Why it failed, or why one that is asleep could not load its model for the last request
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", specta(optional))]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum WorkerState {
    Starting,
    Ready,
    Stopping,
    /// Its process is gone.
    Failed,
}

/// What the queen sends on `/v1/state/stream`: all of it at first and after each change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct QueenSnapshot {
    /// All machines on its list, by name, also those that it can not reach
    pub machines: Vec<MachineStatus>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct MachineStatus {
    pub name: String,
    /// Address of its hive; `None` for this machine while its hive does not run
    pub url: Option<String>,
    pub source: MachineSource,
    #[serde(flatten)]
    pub state: MachineState,
}

/// Where the list of machines has a machine from
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum MachineSource {
    /// `rbee hive add`
    File,
    /// `RBEE_HIVES`
    Environment,
    /// The machine of the queen itself
    Local,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum MachineState {
    /// Not reached yet, and no attempt failed
    Connecting,
    Online {
        /// Version of its hive
        version: String,
        snapshot: HiveSnapshot,
    },
    Offline {
        reason: String,
    },
}
