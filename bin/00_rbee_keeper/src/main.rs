//! `rbee`: the command line, and the desktop app when it is started without a command.
//!
//! Both call the same functions in `queen`, `hives`, `models`, `workers` and `infer`. These give a result or an error,
//! tell a callback what goes on, and print nothing.

mod cli;
mod daemon;
#[cfg(feature = "gui")]
mod desktop;
mod hives;
mod infer;
mod job;
mod models;
mod queen;
#[cfg(feature = "gui")]
mod ssh_hosts;
mod target;
mod workers;

use anyhow::Context;
use clap::Parser;
use std::process::ExitCode;
use tracing_subscriber::EnvFilter;

/// Gets text for people about work that goes on.
type Tell<'a> = &'a mut (dyn FnMut(&str) + Send);

/// What goes to the log: as `RUST_LOG` says, or else from this level
fn log_filter(level: &str) -> anyhow::Result<EnvFilter> {
    match std::env::var("RUST_LOG") {
        Ok(filter) if !filter.trim().is_empty() => {
            EnvFilter::try_new(&filter).with_context(|| format!("RUST_LOG={filter} is not valid"))
        }
        _ => Ok(EnvFilter::new(level)),
    }
}

fn main() -> anyhow::Result<ExitCode> {
    let cli::Cli { json, command } = cli::Cli::parse();
    match command {
        Some(command) => cli::run(command, json),
        #[cfg(feature = "gui")]
        None => desktop::run().map(|()| ExitCode::SUCCESS),
        #[cfg(not(feature = "gui"))]
        None => {
            <cli::Cli as clap::CommandFactory>::command().print_help()?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// Fails when a file of this crate does not have this text. With `UPDATE_BINDINGS` it gets it.
#[cfg(test)]
fn check_file(path: &str, expected: &str) {
    let full = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    if std::env::var_os("UPDATE_BINDINGS").is_some() {
        std::fs::write(&full, expected).unwrap();
    }
    assert!(
        std::fs::read_to_string(&full).unwrap_or_default() == expected,
        "{path} is out of date; run: UPDATE_BINDINGS=1 cargo test -p rbee-keeper"
    );
}
