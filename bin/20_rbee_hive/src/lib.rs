// Purpose: rbee-hive library code
// Status: STUB - Awaiting implementation

#![warn(missing_docs)]
#![warn(clippy::all)]

//! rbee-hive library
//!
//! Core library code for rbee-hive daemon

pub mod heartbeat; // Hive heartbeat to queen
pub mod hive_check; // Hive narration check (tests SSE streaming)

/// Operation handlers (split from job_router.rs)
///
/// Contains focused modules for different operation types:
/// - hive: Hive management operations
/// - worker: Worker catalog and process operations
/// - model: Model catalog and provisioning operations
pub mod operations;

/// PKGBUILD parser for worker installation
///
/// Parses Arch Linux PKGBUILD format to extract build instructions.
pub mod pkgbuild_parser;

/// PKGBUILD executor for worker installation
///
/// Executes build() and package() functions from parsed PKGBUILD files.
pub mod pkgbuild_executor;
pub mod source_fetcher; // Source fetcher for PKGBUILD (git clone, etc.)
pub mod worker_install; // Worker binary installation handler
