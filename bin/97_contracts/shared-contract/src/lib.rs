//! shared-contract
//!
//! Common contract types shared between workers and hives
//!
//! # Purpose
//!
//! This crate provides the foundation types that both `worker-contract` and
//! `hive-contract` build upon. By extracting common types here, we ensure:
//!
//! - **Consistency**: Same types used everywhere
//! - **DRY**: No duplication between worker and hive contracts
//! - **Maintainability**: Change once, applies to both
//!
//! # Architecture
//!
//! ```text
//! shared-contract (common types)
//!     ↓
//!     ├─→ worker-contract (worker-specific)
//!     └─→ hive-contract (hive-specific)
//! ```
//!
//! # What Lives Here
//!
//! - **Status types**: Health status, operational status

#![warn(missing_docs)]
#![warn(clippy::all)]

/// Status types (health, operational state)
pub mod status;

// Re-export commonly used types
pub use status::{HealthStatus, OperationalStatus};
