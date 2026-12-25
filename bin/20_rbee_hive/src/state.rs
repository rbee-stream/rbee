//! `GET /v1/state/stream`: the devices and workers of this hive

use crate::workers::Workers;
use axum::{response::sse::Event, response::IntoResponse, routing::get, Router};
use rbee_contract::HiveSnapshot;
use std::convert::Infallible;
use tokio_util::sync::CancellationToken;

pub(crate) fn routes(workers: Workers, stopping: CancellationToken) -> Router {
    Router::new().route("/v1/state/stream", get(move || async move { follow(workers, stopping).await }))
}

/// A snapshot now and after each change, until `stopping` fires
async fn follow(workers: Workers, stopping: CancellationToken) -> impl IntoResponse {
    let mut changes = workers.changes();
    let mut snapshot = HiveSnapshot { devices: workers.devices().await, workers: changes.workers() };
    rbee_jobs::sse(async_stream::stream! {
        loop {
            let json = serde_json::to_string(&snapshot).expect("a snapshot has only text keys");
            yield Ok::<_, Infallible>(Event::default().data(json));
            loop {
                if stopping.run_until_cancelled(changes.next()).await.is_none() {
                    return;
                }
                let devices = changes.devices().unwrap_or_else(|| snapshot.devices.clone());
                let now = HiveSnapshot { devices, workers: changes.workers() };
                if now != snapshot {
                    snapshot = now;
                    break;
                }
            }
        }
    })
}
