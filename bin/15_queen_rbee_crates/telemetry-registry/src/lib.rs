//! queen-rbee-telemetry-registry
//!
//! Hive registry for queen-rbee
//!
//! The queen follows the state stream of each hive (GET /v1/state/stream) and keeps the last snapshot here, in RAM.

#![warn(missing_docs)]
#![warn(clippy::all)]

mod registry;
pub use registry::{InFlightGuard, TelemetryRegistry};
