//! HTTP endpoints for queen-rbee
//!
//!
//! ## Architecture
//!
//! All HTTP-specific code lives in this module. We keep HTTP wrappers separate
//! from business logic crates to avoid polluting pure Rust code with HTTP dependencies.
//!
//! **Pattern:**
//! - Business logic → Lives in crates (pure Rust, no HTTP)
//! - HTTP wrappers → Live HERE (thin wrappers that call crate functions)
//!
//! ## Modules
//!
//! - `health` - Health check endpoint
//! - `heartbeat` - Hive heartbeat endpoint
//! - `heartbeat_stream` - SSE endpoint for live heartbeat updates
//! - `jobs` - Job creation and SSE streaming endpoints
//! - `build_info` - Build information endpoint
//! - `shutdown` - Graceful shutdown endpoint

pub mod health;
pub mod heartbeat;
pub mod heartbeat_stream; // Live heartbeat streaming
pub mod info; // Queen info endpoint for service discovery
pub mod jobs;
pub mod openai; // OpenAI-compatible /v1/models and /v1/chat/completions
pub mod shutdown; // Graceful shutdown endpoint
pub mod static_files; // Static file serving for web UI
pub mod dev_proxy; // Development proxy to Vite dev server

// Re-export commonly used types
pub use health::handle_health;
pub use heartbeat::{
    handle_hive_ready, // Hive ready callback (discovery)
    HeartbeatState,
    HttpHeartbeatAcknowledgement,
};
pub use heartbeat_stream::handle_heartbeat_stream; // Live heartbeat streaming
pub use openai::{handle_chat_completions, handle_list_models};
pub use info::handle_info; // Queen info handler
pub use jobs::{handle_cancel_job, handle_create_job, handle_stream_job, SchedulerState}; // , TEAM-305-FIX: Added handle_cancel_job
pub use shutdown::handle_shutdown; // Graceful shutdown handler
pub use static_files::create_static_router; // Static file serving for web UI
pub use dev_proxy::dev_proxy_handler; // Development proxy handler
