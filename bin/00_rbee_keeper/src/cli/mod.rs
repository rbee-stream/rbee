//! CLI argument definitions for rbee-keeper
//!
//! All action enums moved to handlers to eliminate duplication

mod commands;

pub use commands::{Cli, Commands};
// Re-export from handlers (single source of truth)
pub use crate::handlers::hive_lifecycle::HiveLifecycleAction;
pub use crate::handlers::hive_jobs::HiveJobsAction;
pub use crate::handlers::model::ModelAction;
pub use crate::handlers::queen::QueenAction;
pub use crate::handlers::worker::{WorkerAction, WorkerProcessAction};
