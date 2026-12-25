use crate::QueenState;
use axum::{extract::State, Json};
use rbee_contract::HiveReady;

/// `POST /v1/hive/ready`: a hive on this machine says that it runs, and the queen follows its state from now on.
pub(crate) async fn handle_hive_ready(State(state): State<QueenState>, Json(hive): Json<HiveReady>) {
    tracing::info!("Hive '{}' is ready at {}", hive.hive_id, hive.hive_url);
    state.subscriber.follow(hive.hive_id, hive.hive_url);
}
