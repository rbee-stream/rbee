//! The queen's subscription to a hive's telemetry

use axum::{response::sse::Event, routing::get, serve::ListenerExt, Router};
use futures::{stream, StreamExt};
use queen_rbee::start_hive_subscription;
use queen_rbee_telemetry_registry::TelemetryRegistry;
use rbee_contract::{HealthStatus, HiveEvent, HiveInfo, OperationalStatus, QueenEvent};
use rbee_daemon::{Peers, HIVE};
use std::convert::Infallible;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast;
use tokio::time::sleep;

/// What a queen knows that follows the hive "pc", which answers with `hive`
async fn follow(hive: Router) -> (Arc<TelemetryRegistry>, broadcast::Receiver<QueenEvent>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    // A small packet must not wait for the acknowledgement of the last one: a paused clock runs away in the meantime.
    let listener = listener.tap_io(|connection| connection.set_nodelay(true).unwrap());
    tokio::spawn(async move { axum::serve(listener, hive).await.unwrap() });

    let registry = Arc::new(TelemetryRegistry::new());
    let (event_tx, events) = broadcast::channel(10);
    let http = rbee_jobs::JobClient::http();
    let hives = Peers { state_dir: "/nowhere".into(), daemon: &HIVE, remote: None };
    start_hive_subscription(http, hives, url, "pc".into(), registry.clone(), event_tx);
    (registry, events)
}

#[tokio::test(start_paused = true)]
async fn an_idle_hive_stays_online() {
    let connections = Arc::new(AtomicUsize::new(0));
    let count = connections.clone();
    // One event, and after that only what keeps the stream alive
    let hive_info = HiveInfo {
        id: "localhost".into(),
        hostname: "127.0.0.1".into(),
        port: 7835,
        operational_status: OperationalStatus::Ready,
        health_status: HealthStatus::Healthy,
        version: "test".into(),
    };
    let telemetry = HiveEvent::Telemetry {
        hive_id: "localhost".into(),
        hive_info,
        timestamp: String::new(),
        workers: vec![],
    };
    let telemetry = serde_json::to_string(&telemetry).unwrap();
    let hive = Router::new().route(
        "/v1/heartbeats/stream",
        get(move || {
            count.fetch_add(1, Ordering::SeqCst);
            let first = stream::iter([Ok::<_, Infallible>(
                Event::default().event("heartbeat").data(telemetry.clone()),
            )]);
            async move { rbee_jobs::sse(first.chain(stream::pending())) }
        }),
    );
    let (registry, mut events) = follow(hive.layer(rbee_jobs::protocol_layer("test"))).await;
    events.recv().await.unwrap();
    for second in 0..600 {
        assert!(registry.get_hive("pc").is_some(), "gone after {second} s");
        sleep(Duration::from_secs(1)).await;
    }
    assert_eq!(connections.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_hive_of_another_version_is_not_used() {
    let asked = Arc::new(tokio::sync::Notify::new());
    let asks = asked.clone();
    let answer = move || {
        asks.notify_one();
        async { ([("x-rbee-protocol", "99")], rbee_jobs::sse(stream::pending::<Result<Event, Infallible>>())) }
    };
    let (registry, _events) = follow(Router::new().route("/v1/heartbeats/stream", get(answer))).await;
    asked.notified().await;
    sleep(Duration::from_millis(300)).await;
    assert!(registry.get_hive("pc").is_none());
}
