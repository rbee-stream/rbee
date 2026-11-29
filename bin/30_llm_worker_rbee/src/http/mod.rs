//! HTTP API for llama-orch workers
//!
//! This module provides platform-agnostic HTTP server infrastructure for workers,
//! including:
//! - Server lifecycle management (`server`)
//! - Route configuration (`routes`)
//! - Health endpoint (`health`)
//! - Execute endpoint (`execute`)
//! - Loading progress endpoint (`loading`) -
//! - Ready endpoint (`ready`) -
//! - Platform abstraction (`backend`)
//!
//! # Spec References
//! - M0-W-1110: Server initialization
//! - M0-W-1320: Health endpoint
//! - M0-W-1330: Execute endpoint
//! - `SSE_IMPLEMENTATION_PLAN.md` Phase 2: Loading progress
//!
//! Integrated by: (from worker-http crate)
//! Modified by: (added loading progress)
//! Modified by: (added stream endpoint for dual-call pattern)

pub mod backend;
pub mod jobs;
pub mod health;
pub mod loading;
pub mod middleware; // Authentication middleware
pub mod narration_channel; // Narration SSE channel
pub mod ready; // Worker readiness endpoint
pub mod routes;
pub mod server;
pub mod sse;
pub mod stream; // Stream endpoint for dual-call pattern
pub mod validation;

// Re-export commonly used types
pub use backend::{AppState, InferenceBackend};
pub use middleware::AuthState;
pub use routes::create_router;
pub use server::HttpServer;

// ---
// Built by Foundation-Alpha 🏗️
