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
pub mod protocol; // Protocol handler for rbee:// URLs
pub mod ssh_resolver; // SSH config resolver middleware
pub mod tracing_init;

// Re-export commonly used types
pub use config::Config;
pub use handlers::{
    handle_hive_lifecycle, handle_infer, handle_model, handle_queen, handle_status, handle_worker,
};

// Tauri-specific module (always available for GUI binary)
pub mod process_utils;
pub mod tauri_commands; // Process output streaming utilities

// Re-export tracing init functions for convenience
pub use tracing_init::{init_cli_tracing, init_gui_tracing, NarrationEvent};
