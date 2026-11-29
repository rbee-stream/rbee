//! Utility modules
//!
//! Utilities that don't fit operation pattern
//! Config types are in types/, not here
//!
//! CLEANUP - Removed unused local-only utilities:
//! - find.rs: Local binary finding (not for remote)
//! - paths.rs: Local path helpers (not for remote)
//! - pid.rs: Local PID file management (not for remote)
//! - timeout.rs: Obsolete (replaced by #[with_timeout] attribute)
//!
//! - poll.rs: Duplicated code, use health-poll crate instead
//!

pub mod binary;
pub mod local; // Local helpers (NOT for localhost bypass - kept for potential future use)
pub mod ssh; // SSH/SCP operations (core remote functionality)

// Re-export main functions
pub use binary::check_binary_installed;
// Local_copy and local_exec are NOT exported - use lifecycle-local for local operations
pub use ssh::{scp_upload, ssh_exec}; // SSH helpers

// Re-export serde utilities from shared crate
pub use lifecycle_shared::utils::{deserialize_systemtime, serialize_systemtime};
