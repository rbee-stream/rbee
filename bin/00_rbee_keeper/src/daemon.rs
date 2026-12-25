//! Runs the program of a daemon, here or on another machine. The daemon crate does the work there.

use anyhow::{bail, Context, Result};
use rbee_daemon::machines::{INSTALL, LOCALHOST};
use rbee_daemon::{Daemon, Status, OTHER_SETTINGS, STOPPED};
use std::process::ExitCode;

use crate::target::{Done, Target, NOT_FOUND};

/// Run one command of a daemon. An error when its program is not there or fails.
pub(crate) async fn run(daemon: &Daemon, machine: &str, target: &Target, args: &[&str]) -> Result<Done> {
    succeeded(daemon, machine, target.run(daemon.program, args, b"").await?)
}

fn succeeded(daemon: &Daemon, machine: &str, done: Done) -> Result<Done> {
    match done.code {
        0 => Ok(done),
        NOT_FOUND => bail!(not_installed(daemon, machine)),
        OTHER_SETTINGS if machine == LOCALHOST => bail!("{}\nOr: rbee {} restart", done.reason(), daemon.name),
        OTHER_SETTINGS => bail!("{}\nFrom here: rbee {} restart {machine}", done.reason(), daemon.name),
        _ => bail!("{} on '{machine}': {}", daemon.program, done.reason()),
    }
}

pub(crate) fn not_installed(daemon: &Daemon, machine: &str) -> String {
    let install = match machine {
        LOCALHOST => INSTALL.to_string(),
        _ => format!("rbee hive install {machine}"),
    };
    format!("There is no {} on '{machine}'. Install it with: {install}", daemon.program)
}

/// `None` when its program is not there
pub(crate) async fn status(daemon: &Daemon, machine: &str, target: &Target) -> Result<Option<Status>> {
    let done = target.run(daemon.program, &["status"], b"").await?;
    match done.code {
        NOT_FOUND => return Ok(None),
        0 | STOPPED => {}
        _ => succeeded(daemon, machine, done.clone()).map(drop)?,
    }
    let status = serde_json::from_str(&done.out);
    status.map(Some).with_context(|| format!("{} on '{machine}' gave no status", daemon.program))
}

/// Print the status, with the exit code that the daemon's own command has for it
pub(crate) fn print_status(status: &Status) -> Result<ExitCode> {
    println!("{}", serde_json::to_string_pretty(status)?);
    Ok(match status {
        Status::Stopped => ExitCode::from(STOPPED as u8),
        Status::Running { .. } | Status::Starting { .. } => ExitCode::SUCCESS,
    })
}
