//! HTTP endpoints for rbee-hive
//!
//! Job-based architecture - ALL operations go through POST /v1/jobs

pub mod auth; // Browser pairing, bearer tokens, origin allow-list
pub mod jobs;
pub mod shutdown; // Graceful shutdown endpoint
pub mod heartbeat_stream; // SSE heartbeat stream
pub mod dev_proxy; // Development proxy
pub mod static_files; // Static file serving

// Re-export commonly used types
pub use shutdown::handle_shutdown; // Graceful shutdown handler
pub use heartbeat_stream::handle_heartbeat_stream;
pub use dev_proxy::{dev_proxy_handler, DevProxyState}; // Development proxy handler with state
pub use static_files::create_static_router; // Static file router
