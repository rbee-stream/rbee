use crate::QueenState;
use axum::{
    extract::State,
    response::{sse::Event, IntoResponse},
};
use rbee_contract::{Machine, QueenSnapshot};
use std::convert::Infallible;

/// `GET /v1/state/stream`: the connected hives and their workers, now and after each change, until the queen stops
pub(crate) async fn handle_state_stream(State(state): State<QueenState>) -> impl IntoResponse {
    let mut online = state.hive_registry.online();
    rbee_jobs::sse(async_stream::stream! {
        loop {
            let hives = online.borrow_and_update().clone();
            let machines = hives.into_iter().map(|(name, snapshot)| Machine { name, snapshot }).collect();
            let snapshot = serde_json::to_string(&QueenSnapshot { machines }).expect("a snapshot has only text keys");
            yield Ok::<_, Infallible>(Event::default().data(snapshot));
            if !matches!(state.stopping.run_until_cancelled(online.changed()).await, Some(Ok(()))) {
                return;
            }
        }
    })
}
