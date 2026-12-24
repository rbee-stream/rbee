//! The telemetry of this hive: what its workers do, as events

use axum::{
    response::{sse::Event, IntoResponse},
    routing::get,
    Router,
};
use rbee_contract::{HiveEvent, HiveInfo};
use std::convert::Infallible;
use std::time::Duration;
use tokio::sync::broadcast;
use tokio::time::interval;
use tokio_util::sync::CancellationToken;

/// `GET /v1/heartbeats/stream`: the events of `events` until `stopping` fires
pub(crate) fn routes(events: broadcast::Sender<HiveEvent>, stopping: CancellationToken) -> Router {
    let stream = move || async move { follow(events.subscribe(), stopping) };
    Router::new().route("/v1/heartbeats/stream", get(stream))
}

fn follow(mut events: broadcast::Receiver<HiveEvent>, stopping: CancellationToken) -> impl IntoResponse {
    rbee_jobs::sse(async_stream::stream! {
        while let Some(event) = stopping.run_until_cancelled(events.recv()).await {
            match event {
                Ok(event) => {
                    let json = serde_json::to_string(&event).unwrap_or_else(|_| "{}".to_string());
                    yield Ok::<_, Infallible>(Event::default().event("heartbeat").data(json));
                }
                Err(error) => {
                    tracing::warn!("A reader of the telemetry is too slow: {error}");
                    break;
                }
            }
        }
    })
}

/// Start the task that sends the state of the workers every second.
pub(crate) fn start(hive_info: HiveInfo) -> broadcast::Sender<HiveEvent> {
    let (events, _) = broadcast::channel(100);
    let sender = events.clone();
    tokio::spawn(async move {
        let mut interval = interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            let workers = rbee_hive_monitor::collect_all_workers().await.unwrap_or_else(|error| {
                tracing::warn!("Could not read the state of the workers: {error:#}");
                Vec::new()
            });
            // Fails only when nobody listens
            let _ = sender.send(HiveEvent::Telemetry {
                hive_id: hive_info.id.clone(),
                hive_info: hive_info.clone(),
                timestamp: chrono::Utc::now().to_rfc3339(),
                workers,
            });
        }
    });
    events
}
