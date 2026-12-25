use crate::{machines::snapshot, QueenState};
use axum::{
    extract::State,
    response::{sse::Event, IntoResponse},
};
use std::convert::Infallible;

/// `GET /v1/state/stream`: the machines and their workers, now and after each change, until the queen stops
pub(crate) async fn handle_state_stream(State(state): State<QueenState>) -> impl IntoResponse {
    let mut machines = state.machines.watch();
    rbee_jobs::sse(async_stream::stream! {
        loop {
            let snapshot = snapshot(&machines.borrow_and_update());
            let snapshot = serde_json::to_string(&snapshot).expect("a snapshot has only text keys");
            yield Ok::<_, Infallible>(Event::default().data(snapshot));
            if !matches!(state.stopping.run_until_cancelled(machines.changed()).await, Some(Ok(()))) {
                return;
            }
        }
    })
}
