//! The queen, which always runs on this machine

use anyhow::{bail, Context, Result};
use futures::{pin_mut, StreamExt};
use rbee_contract::QueenSnapshot;
use rbee_control::{daemon, Target, Tell};
use rbee_daemon::machines::{update_command, LOCALHOST};
use rbee_daemon::{Address, Status, QUEEN};
use rbee_jobs::JobClient;


/// Start the queen in the background, or with systemd when that has a unit for it.
pub(crate) async fn start(tell: Tell<'_>) -> Result<Status> {
    tell("Starting the queen");
    run_with("start").await
}

/// Stop the queen and start it with the settings of now.
pub(crate) async fn restart(tell: Tell<'_>) -> Result<Status> {
    tell("Starting the queen again");
    run_with("restart").await
}

async fn run_with(command: &str) -> Result<Status> {
    daemon::run(&QUEEN, LOCALHOST, &Target::Local, &[command]).await?;
    let status = status().await?;
    if !matches!(status, Status::Running { .. }) {
        bail!("The queen started, but does not run any more");
    }
    Ok(status)
}

/// Tells what the queen said.
pub(crate) async fn stop(tell: Tell<'_>) -> Result<()> {
    tell(daemon::run(&QUEEN, LOCALHOST, &Target::Local, &["stop"]).await?.err.trim());
    Ok(())
}

pub(crate) async fn status() -> Result<Status> {
    daemon::status(&QUEEN, LOCALHOST, &Target::Local).await
}

/// Where it answers, and with which key. An error when it does not run.
pub(crate) fn address() -> Result<Address> {
    let state_dir = rbee_daemon::state_dir(|name| std::env::var(name).ok())?;
    rbee_daemon::local(&state_dir, &QUEEN)
}

/// Client for the queen. An error when it does not run.
pub(crate) fn client() -> Result<JobClient> {
    Ok(rbee_control::client(address()?, QUEEN.name.to_string(), update_command(LOCALHOST, &QUEEN)))
}

/// The machines as the queen sees them now, and their workers
pub(crate) async fn machines() -> Result<QueenSnapshot> {
    snapshot(&client()?).await
}

async fn snapshot(queen: &JobClient) -> Result<QueenSnapshot> {
    let (_, states) = queen.events("/v1/state/stream").await?;
    pin_mut!(states);
    let state = states.next().await.context("The queen is stopping")??;
    serde_json::from_str(&state.data).context("The queen sent a state that can not be read")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbee_control::testing::serve;
    use axum::{response::sse::Event, routing::get, Router};
    use rbee_contract::{MachineSource, MachineState, MachineStatus};
    use std::convert::Infallible;

    #[tokio::test]
    async fn the_machines_are_those_of_its_first_state() {
        let offline = MachineStatus {
            name: "gpu".into(),
            url: Some("http://gpu:1".into()),
            source: MachineSource::File,
            state: MachineState::Offline { reason: "refused the token".into() },
        };
        let expected = QueenSnapshot { machines: vec![offline] };
        let state = serde_json::to_string(&expected).unwrap();
        let answer = move || async move {
            let first = futures::stream::iter([Ok::<_, Infallible>(Event::default().data(state))]);
            rbee_jobs::sse(first.chain(futures::stream::pending()))
        };
        let queen = serve(Router::new().route("/v1/state/stream", get(answer))).await;
        assert_eq!(snapshot(&queen).await.unwrap(), expected);
    }
}
