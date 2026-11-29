//! Shared utilities for lifecycle operations
//!

pub mod serde;

// Re-export serde utilities for convenience
pub use serde::{deserialize_systemtime, serialize_systemtime};
