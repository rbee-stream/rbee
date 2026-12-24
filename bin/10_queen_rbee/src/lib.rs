// Purpose: queen-rbee library code

#![warn(missing_docs)]
#![warn(clippy::all)]

//! queen-rbee library
//!

pub mod hive_forwarder;
pub mod hive_subscriber; // Subscribe to hive SSE streams
pub mod http;
pub mod job_router; // Job routing and operation dispatch
pub mod rhai;
