//! What can be done with the machines: install, start and stop their hives, and keep the list of them; and what the
//! hives do with models and workers.
//!
//! The command line, the desktop app and the MCP server of the queen call the same functions here. These give a result
//! or an error, tell a callback what goes on, and print nothing.

pub mod daemon;
pub mod hives;
mod job;
pub mod models;
mod ssh_hosts;
mod target;
#[cfg(feature = "testing")]
pub mod testing;
pub mod workers;

pub use job::client;
pub use target::Target;

/// Gets text for people about work that goes on.
pub type Tell<'a> = &'a mut (dyn FnMut(&str) + Send);
