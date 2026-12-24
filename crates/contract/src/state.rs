use crate::Backend;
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum DeviceType {
    Gpu,
    Cpu,
}

/// A running worker as its hive sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct ProcessStats {
    pub pid: u32,
    /// Service group ("llm")
    pub group: String,
    /// Port the worker listens on
    pub instance: String,
    pub cpu_pct: f64,
    pub rss_mb: u64,
    pub io_r_mb_s: f64,
    pub io_w_mb_s: f64,
    pub uptime_s: u64,
    /// 0.0 when idle
    pub gpu_util_pct: f64,
    pub vram_mb: u64,
    pub total_vram_mb: u64,
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct HiveInfo {
    /// The name the queen knows it by, or "localhost" for itself
    pub id: String,
    pub hostname: String,
    pub port: u16,
    pub operational_status: OperationalStatus,
    pub health_status: HealthStatus,
    pub version: String,
}

/// A hive that answers is ready; no hive ever sent anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum OperationalStatus {
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum HealthStatus {
    Healthy,
}

/// What a hive sends on `/v1/heartbeats/stream`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HiveEvent {
    Telemetry {
        hive_id: String,
        hive_info: HiveInfo,
        /// RFC 3339
        timestamp: String,
        workers: Vec<ProcessStats>,
    },
}

/// What the queen sends on `/v1/heartbeats/stream`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum QueenEvent {
    HiveTelemetry {
        hive_id: String,
        /// RFC 3339
        timestamp: String,
        workers: Vec<ProcessStats>,
    },
    Queen {
        workers_online: usize,
        workers_available: usize,
        hives_online: usize,
        hives_available: usize,
        worker_ids: Vec<String>,
        hive_ids: Vec<String>,
        /// RFC 3339
        timestamp: String,
    },
}

/// A hive tells the queen where it is: `POST /v1/hive/ready`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HiveReady {
    pub hive_id: String,
    pub hive_url: String,
}
