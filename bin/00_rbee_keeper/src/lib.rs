//! rbee-keeper library - Shared code for CLI and GUI
//!
//!
//! This library exposes all the core functionality that both the CLI
//! and GUI interfaces can use.

pub mod cli;
mod daemon;
pub mod handlers;
mod hives;
pub mod job_client;
#[cfg(feature = "gui")]
mod ssh_hosts;
mod target;
pub mod tracing_init;

// Re-export commonly used types
pub use handlers::{
    handle_hive_lifecycle, handle_infer, handle_model, handle_queen, handle_status, handle_worker,
};

// Commands the desktop app's frontend calls
#[cfg(feature = "gui")]
pub mod tauri_commands;

// Re-export tracing init functions for convenience
#[cfg(feature = "gui")]
pub use tracing_init::init_gui_tracing;
pub use tracing_init::{init_cli_tracing, NarrationEvent};
