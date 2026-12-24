//! Timeout Enforcer - Hard timeout enforcement with visual countdown
//!
//! Created by:
//!
//! # Purpose
//! Prevents hanging operations by enforcing hard timeouts with visual feedback.
//! Every operation that could hang MUST use this crate.
//!
//! # Features
//! - Hard timeout enforcement (operation WILL fail after timeout)
//! - Visual countdown in terminal (shows remaining time)
//! - Clear error messages when timeout occurs
//! - Zero tolerance for hanging operations
//! - **Universal**: Works in client, server, and WASM contexts
//!
//! # Usage
//!
//! ```no_run
//! use timeout_enforcer::TimeoutEnforcer;
//! use std::time::Duration;
//!
//! async fn my_operation() -> anyhow::Result<String> {
//!     // Your operation here
//!     Ok("done".to_string())
//! }
//!
//! #[tokio::main]
//! async fn main() -> anyhow::Result<()> {
//!     let result = TimeoutEnforcer::new(Duration::from_secs(30))
//!         .with_label("Starting queen-rbee")
//!         .enforce(my_operation())
//!         .await?;
//!     Ok(())
//! }
//! ```

// Modular structure for better readability
mod enforcement;
mod enforcer;

#[cfg(test)]
mod tests;

// Re-export main struct
pub use enforcer::TimeoutEnforcer;

// Re-export attribute macro for ergonomic usage
/// Attribute macro to enforce timeouts on async functions
///
/// # Example
/// ```rust,ignore
/// use timeout_enforcer::with_timeout;
///
/// #[with_timeout(secs = 30, label = "Slow operation")]
/// async fn slow_operation() -> anyhow::Result<String> {
///     // ... operation ...
///     Ok("done".into())
/// }
/// ```
pub use timeout_enforcer_macros::with_timeout;

// Core implementation moved to separate modules
// See enforcer.rs for struct definition
// See enforcement.rs for timeout logic
// See tests.rs for unit tests
