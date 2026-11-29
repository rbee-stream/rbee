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
//! - ssh.rs: lifecycle-local manages LOCAL daemons only, no SSH needed
//!

pub mod binary;
pub mod local; // Local process execution (bypasses SSH for localhost)

// Re-export main functions
// Export get_binary_mode and is_release_binary for build mode detection
pub use binary::{check_binary_exists, get_binary_mode, is_release_binary, CheckMode};
pub use local::{local_copy, local_exec}; // Local execution helpers

// Re-export serde utilities from shared crate
pub use lifecycle_shared::utils::{deserialize_systemtime, serialize_systemtime};
