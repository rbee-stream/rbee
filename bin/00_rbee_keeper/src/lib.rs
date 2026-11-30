//! rbee-keeper library - Shared code for CLI and GUI
//!
//!
//! This library exposes all the core functionality that both the CLI
//! and GUI interfaces can use.

pub mod cli;
pub mod config;
pub mod handlers;
pub mod job_client;
pub mod platform; // Cross-platform abstraction layer
#[cfg(feature = "gui")]
pub mod protocol; // Protocol handler for rbee:// URLs
pub mod ssh_resolver; // SSH config resolver middleware
pub mod tracing_init;

// Re-export commonly used types
pub use config::Config;
pub use handlers::{
    handle_hive_lifecycle, handle_infer, handle_model, handle_queen, handle_status, handle_worker,
};

pub mod process_utils; // Process output streaming utilities
// Commands the desktop app's frontend calls
#[cfg(feature = "gui")]
pub mod tauri_commands;

// Re-export tracing init functions for convenience
#[cfg(feature = "gui")]
pub use tracing_init::init_gui_tracing;
pub use tracing_init::{init_cli_tracing, NarrationEvent};
