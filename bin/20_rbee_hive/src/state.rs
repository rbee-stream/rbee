//! `GET /v1/state/stream`: all that this hive knows of its devices, models and workers

use crate::job_router::HiveState;
use axum::{
    response::{sse::Event, IntoResponse, Response},
    routing::get,
    Router,
};
use rbee_contract::{ErrorCode, HiveSnapshot, JobError};
use std::convert::Infallible;
use tokio_util::sync::CancellationToken;

pub(crate) fn routes(hive: HiveState, stopping: CancellationToken) -> Router {
    Router::new().route("/v1/state/stream", get(move || async move { follow(hive, stopping).await }))
}

/// A snapshot now and after each change, until `stopping` fires. After that none, because the workers are going.
async fn follow(HiveState { models, workers }: HiveState, stopping: CancellationToken) -> Response {
    let (mut changes, mut downloads) = (workers.changes(), models.changes());
    // The first look can take a while.
    workers.devices().await;
    if stopping.is_cancelled() {
        return rbee_jobs::refusal(JobError::new(ErrorCode::Unavailable, "The hive is stopping"));
    }
    let mut last = None;
    rbee_jobs::sse(async_stream::stream! {
        loop {
            // First, so that a change during the look at the models gives another look.
            downloads.mark_unchanged();
            let devices = workers.with_obstacles(changes.devices()).await;
            let now = HiveSnapshot {
                devices,
                workers: changes.workers(),
                installed: workers.installed().workers,
                models: models.list(|id| workers.users_of(id)).models,
            };
            if last.as_ref() != Some(&now) {
                let json = serde_json::to_string(&now).expect("a snapshot has only text keys");
                yield Ok::<_, Infallible>(Event::default().data(json));
                last = Some(now);
            }
            tokio::select! {
                _ = stopping.cancelled() => return,
                _ = changes.next() => {}
                Ok(()) = downloads.changed() => {}
            }
        }
    })
    .into_response()
}

/// The snapshots that a hive sends, each after at most 20 s
#[cfg(test)]
pub(crate) async fn snapshots(hive: HiveState, stopping: CancellationToken) -> impl AsyncFnMut() -> Option<HiveSnapshot> {
    use futures::StreamExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1/state/stream", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, routes(hive, stopping)).await.unwrap() });
    let mut events = Box::pin(rbee_jobs::sse_events(reqwest::get(url).await.unwrap()));
    async move || {
        let event = tokio::time::timeout(std::time::Duration::from_secs(20), events.next()).await.expect("no snapshot");
        event.map(|event| serde_json::from_str(&event.unwrap().data).unwrap())
    }
}
