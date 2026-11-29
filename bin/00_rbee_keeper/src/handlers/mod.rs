//! Command handlers for rbee-keeper
//!
//!
//! Each handler module implements the business logic for a specific
//! command category (queen, hive, worker, model, infer).

// Auto-run logic for marketplace protocol handler
pub mod auto_run;
// Made public so HiveLifecycleAction can be re-exported from cli/mod.rs
pub mod hive_lifecycle;
// Contains both HiveJobsAction enum and handler functions
pub mod hive_jobs;
mod infer;
// Made public so ModelAction can be re-exported from cli/mod.rs
pub mod model;
// Made public so QueenAction can be re-exported from cli/mod.rs
pub mod queen;
mod self_check;
mod status;
// Made public so WorkerAction can be re-exported from cli/mod.rs
pub mod worker;

// Export auto-run functions
pub use auto_run::{auto_run_model, auto_run_worker};
// Export hive lifecycle handler
pub use hive_lifecycle::handle_hive_lifecycle;
// Export hive jobs handler and helpers
pub use hive_jobs::{handle_hive_jobs, submit_hive_job, get_hive_url};
pub use infer::handle_infer;
pub use model::handle_model;
pub use queen::handle_queen;
pub use self_check::handle_self_check;
pub use status::handle_status;
pub use worker::handle_worker;
