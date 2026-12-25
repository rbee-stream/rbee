//! Runs the program of a daemon, here or on another machine. The daemon crate does the work there.

use anyhow::{bail, Context, Result};
use rbee_daemon::machines::{INSTALL, LOCALHOST};
use rbee_daemon::{Daemon, Status, OTHER_SETTINGS, STOPPED};

use crate::target::{Done, Target, NOT_FOUND};

/// Run one command of a daemon. An error when its program is not there or fails.
pub(crate) async fn run(daemon: &Daemon, machine: &str, target: &Target, args: &[&str]) -> Result<Done> {
    succeeded(daemon, machine, target.run(daemon.program, args, b"").await?)
}

fn succeeded(daemon: &Daemon, machine: &str, done: Done) -> Result<Done> {
    match done.code {
        0 => Ok(done),
        NOT_FOUND => {
            let install = match machine {
                LOCALHOST => INSTALL.to_string(),
                _ => format!("rbee hive install {machine}"),
            };
            bail!("There is no {} on '{machine}'. Install it with: {install}", daemon.program)
        }
        OTHER_SETTINGS if machine == LOCALHOST => bail!("{}\nOr: rbee {} restart", done.reason(), daemon.name),
        OTHER_SETTINGS => bail!("{}\nFrom here: rbee {} restart {machine}", done.reason(), daemon.name),
        _ => bail!("{} on '{machine}': {}", daemon.program, done.reason()),
    }
}

/// Whether and where a daemon runs. An error when its program is not there.
pub(crate) async fn status(daemon: &Daemon, machine: &str, target: &Target) -> Result<Status> {
    let done = target.run(daemon.program, &["status"], b"").await?;
    let done = if done.code == STOPPED { done } else { succeeded(daemon, machine, done)? };
    serde_json::from_str(&done.out).with_context(|| format!("{} on '{machine}' gave no status", daemon.program))
}
