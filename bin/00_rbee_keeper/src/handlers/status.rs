//! Shows the machines of the queen, whether it reaches them, and their workers

use anyhow::{Context, Result};
use futures::{pin_mut, StreamExt};
use rbee_contract::{MachineState, MachineStatus, QueenSnapshot};
use rbee_jobs::JobClient;

use crate::job_client::queen_client;

pub async fn handle_status() -> Result<()> {
    let state = queen_state(&queen_client()?).await?;
    println!("{}", serde_json::to_string_pretty(&state)?);
    if needs_worker(&state) {
        eprintln!("No connected machine has a worker. Start one with: rbee worker spawn --model <model> --worker <cpu|cuda|metal>");
    }
    Ok(())
}

/// Whether the machines that the queen reaches have no worker. What runs on the others is not known.
fn needs_worker(state: &QueenSnapshot) -> bool {
    let workers = |machine: &MachineStatus| match &machine.state {
        MachineState::Online { snapshot, .. } => Some(snapshot.workers.len()),
        MachineState::Connecting | MachineState::Offline { .. } => None,
    };
    let online: Vec<usize> = state.machines.iter().filter_map(workers).collect();
    !online.is_empty() && online.iter().all(|count| *count == 0)
}

/// What the queen knows now
async fn queen_state(queen: &JobClient) -> Result<QueenSnapshot> {
    let (_, states) = queen.events("/v1/state/stream").await?;
    pin_mut!(states);
    let state = states.next().await.context("The queen is stopping")??;
    serde_json::from_str(&state.data).context("The queen sent a state that can not be read")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job_client::tests::serve;
    use axum::{response::sse::Event, routing::get, Router};
    use rbee_contract::{Backend, HiveSnapshot, MachineSource, WorkerInfo, WorkerKind, WorkerState};
    use std::convert::Infallible;

    #[test]
    fn a_worker_is_missed_only_on_machines_that_are_reached() {
        let needs = |states: &[MachineState]| {
            let machine = |state: &MachineState| MachineStatus {
                name: "gpu".into(),
                url: None,
                source: MachineSource::File,
                state: state.clone(),
            };
            needs_worker(&QueenSnapshot { machines: states.iter().map(machine).collect() })
        };
        let online = |workers| MachineState::Online {
            version: "0.2.0".into(),
            snapshot: HiveSnapshot { devices: Vec::new(), workers },
        };
        let worker = WorkerInfo {
            id: "cpu0-7f3a".into(),
            kind: WorkerKind::Llm,
            backend: Backend::Cpu,
            device: 0,
            model: "m".into(),
            state: WorkerState::Ready,
            active: 0,
            job_id: None,
            reason: None,
        };
        let offline = MachineState::Offline { reason: "refused the token".into() };
        assert!(!needs(&[]));
        assert!(!needs(&[MachineState::Connecting, offline.clone()]));
        assert!(needs(&[offline, online(Vec::new())]));
        assert!(!needs(&[online(Vec::new()), online(vec![worker])]));
    }

    #[tokio::test]
    async fn the_status_is_the_first_state_of_the_queen() {
        let offline = MachineStatus {
            name: "gpu".into(),
            url: Some("http://gpu:7835".into()),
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
        assert_eq!(queen_state(&queen).await.unwrap(), expected);
    }
}
