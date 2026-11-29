//! queen-rbee-telemetry-registry
//!
//! Hive registry for queen-rbee
//!
//! Hives send telemetry (hive info + worker stats) to queen via:
//! - POST /v1/hive-heartbeat (legacy)
//! - SSE GET /v1/heartbeats/stream (new)
//!
//! This registry tracks both hive state and worker telemetry in RAM.

#![warn(missing_docs)]
#![warn(clippy::all)]

mod registry;
pub use registry::{InFlightGuard, TelemetryRegistry};

// Legacy types for backward compatibility
mod types;
pub use types::HiveInfo;

// Backward compatibility type aliases
/// Legacy type alias for TelemetryRegistry (hive operations)
pub type HiveRegistry = TelemetryRegistry;

/// Legacy type alias for TelemetryRegistry (worker operations)  
pub type WorkerRegistry = TelemetryRegistry;
