//! hive-contract
//!
//! Contract definition for hive implementations in the rbee system
//!
//! # Overview
//!
//! This crate defines the types and protocols that ALL hives must implement.
//! Mirrors `worker-contract` but for hives.
//!
//! # Hive Lifecycle
//!
//! ```text
//! Queen spawns hive → Hive starts → Hive reports ready → Hive manages workers
//! ```
//!
//! # Key Concepts
//!
//! - **HiveInfo**: Complete hive state (hostname, port, capabilities, etc.)
//! - **HiveStatus**: Current hive state (uses shared OperationalStatus)
//! - **Hive HTTP API**: Endpoints all hives must implement
//!
//! # Example
//!
//! ```no_run
//! use hive_contract::HiveInfo;
//! use shared_contract::{OperationalStatus, HealthStatus};
//!
//! // Hive creates its info
//! let hive = HiveInfo {
//!     id: "localhost".to_string(),
//!     hostname: "127.0.0.1".to_string(),
//!     port: 9200,
//!     operational_status: OperationalStatus::Ready,
//!     health_status: HealthStatus::Healthy,
//!     version: "0.1.0".to_string(),
//!     // TODO: Add system stats (CPU, RAM, VRAM, temperature)
//! };
//! ```

#![warn(missing_docs)]
#![warn(clippy::all)]

/// Hive contract types
pub mod types;

/// Hive HTTP API specification
pub mod api;

/// Telemetry types moved from rbee-hive-monitor)
pub mod telemetry;

// Re-export main types for convenience
pub use telemetry::{HeartbeatSnapshot, HiveHeartbeatEvent, HiveTelemetry, ProcessStats, QueenHeartbeat};
pub use types::HiveInfo;

// Re-export shared types
pub use shared_contract::{HealthStatus, OperationalStatus};
