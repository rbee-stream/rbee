// HTTP server for SD worker (placeholder)
//
// Provides HTTP infrastructure with operations-contract integration.

pub mod backend;
pub mod health;
pub mod jobs; // Job submission (operations-contract)
pub mod ready;
pub mod routes;
pub mod server;
pub mod stream; // SSE streaming

// Re-export commonly used types
pub use backend::AppState;
pub use routes::create_router;
pub use server::{HttpServer, ServerError};
