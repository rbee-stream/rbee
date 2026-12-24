//! Command handlers for rbee-keeper
//!
//!
//! Each handler module implements the business logic for a specific
//! command category (queen, hive, worker, model, infer).

// Made public so HiveLifecycleAction can be re-exported from cli/mod.rs
pub mod hive_lifecycle;
mod infer;
// Made public so ModelAction can be re-exported from cli/mod.rs
pub mod model;
// Made public so QueenAction can be re-exported from cli/mod.rs
pub mod queen;
mod status;
// Made public so WorkerAction can be re-exported from cli/mod.rs
pub mod worker;

// Export hive lifecycle handler
pub use hive_lifecycle::handle_hive_lifecycle;
pub use infer::handle_infer;
pub use model::handle_model;
pub use queen::handle_queen;
pub use status::handle_status;
pub use worker::handle_worker;
