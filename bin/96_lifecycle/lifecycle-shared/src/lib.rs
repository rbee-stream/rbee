//! lifecycle-shared
//!
//! Shared utilities for lifecycle management (local and remote)
//!
//! # Shared Components
//!
//! ## Types
//! - `HttpDaemonConfig` - Daemon configuration (name, health_url, args, etc.)
//! - `DaemonStatus` - Daemon status information (is_running, is_installed)
//! - `BuildConfig` - Build configuration (daemon_name, target, features)
//!
//! ## Utils
//! - `utils::serde` - Serde helpers for SystemTime serialization
//!
//! # Architecture
//!
//! ```text
//! lifecycle-local ──┐
//!                   ├──> lifecycle-shared (this crate)
//! lifecycle-ssh  ───┘
//! ```
//!
//! # Design Principles
//!
//! 1. **Shared types only** - No execution logic, just data structures
//! 2. **Minimal dependencies** - Only what's needed for types
//! 3. **No SSH or local-specific code** - Pure shared abstractions

#![warn(clippy::all)]

/// Directory where daemon binaries are installed (relative to $HOME)
///
/// Used by install, uninstall, start, and status operations.
/// MUST be consistent across all lifecycle operations.
pub const BINARY_INSTALL_DIR: &str = ".local/bin";

#[doc(hidden)]
pub use tracing;

/// Tell a person what a lifecycle operation is doing
#[macro_export]
macro_rules! n {
    ($action:expr, $($message:tt)+) => { $crate::tracing::info!(action = $action, $($message)+) };
}

pub mod build;
pub mod install;
pub mod start;
pub mod status;
pub mod utils;

// Re-export main types
pub use build::{build_daemon, BuildConfig};
pub use install::resolve_binary_path;
pub use start::{build_start_command, HttpDaemonConfig};
pub use status::{check_health_http, normalize_health_url, DaemonStatus};
