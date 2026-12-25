//! The commands that start and stop the queen, which always runs on this machine

use anyhow::{Context, Result};
use clap::Subcommand;
use rbee_daemon::machines::LOCALHOST;
use rbee_daemon::QUEEN;
use std::process::ExitCode;

use crate::daemon::{not_installed, print_status, run, status};
use crate::target::Target;

#[derive(Subcommand)]
pub enum QueenAction {
    /// Start the queen in the background, or with systemd when that has a unit for it
    Start,
    /// Stop the queen
    Stop,
    /// Stop the queen and start it with the settings of now
    Restart,
    /// Print whether and where the queen runs, as JSON. The exit code is 3 when it does not run
    Status,
}

pub async fn handle_queen(action: QueenAction) -> Result<ExitCode> {
    let command = match action {
        QueenAction::Start => "start",
        QueenAction::Stop => "stop",
        QueenAction::Restart => "restart",
        QueenAction::Status => {
            let status = status(&QUEEN, LOCALHOST, &Target::Local).await?;
            return print_status(&status.with_context(|| not_installed(&QUEEN, LOCALHOST))?);
        }
    };
    let done = run(&QUEEN, LOCALHOST, &Target::Local, &[command]).await?;
    tracing::info!("{}", done.err.trim());
    Ok(ExitCode::SUCCESS)
}
