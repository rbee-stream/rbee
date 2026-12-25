//! The queen's subscription to a hive's state

use axum::{response::sse::Event, routing::get, serve::ListenerExt, Router};
use futures::{stream, StreamExt};
use queen_rbee::HiveSubscriber;
use queen_rbee_telemetry_registry::TelemetryRegistry;
use rbee_contract::{Backend, HiveSnapshot, WorkerInfo, WorkerKind, WorkerState};
use rbee_daemon::{Peers, HIVE};
use std::convert::Infallible;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;

/// The address of a hive that answers with `hive`
async fn serve(hive: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    // A small packet must not wait for the acknowledgement of the last one: a paused clock runs away in the meantime.
    let listener = listener.tap_io(|connection| connection.set_nodelay(true).unwrap());
    tokio::spawn(async move { axum::serve(listener, hive).await.unwrap() });
    url
}

fn subscriber(registry: &Arc<TelemetryRegistry>) -> HiveSubscriber {
    let hives = Peers { state_dir: "/nowhere".into(), daemon: &HIVE, remote: None };
    HiveSubscriber::new(rbee_jobs::JobClient::http(), hives, registry.clone())
}

/// What a queen knows that follows the hive "pc", which answers with `hive`
async fn follow(hive: Router) -> Arc<TelemetryRegistry> {
    let registry = Arc::new(TelemetryRegistry::new());
    subscriber(&registry).follow("pc".into(), serve(hive).await);
    registry
}

#[tokio::test(start_paused = true)]
async fn an_idle_hive_stays_online() {
    let connections = Arc::new(AtomicUsize::new(0));
    let count = connections.clone();
    // One event, and after that only what keeps the stream alive
    let snapshot = serde_json::to_string(&HiveSnapshot { devices: vec![], workers: vec![] }).unwrap();
    let hive = Router::new().route(
        "/v1/state/stream",
        get(move || {
            count.fetch_add(1, Ordering::SeqCst);
            let first = stream::iter([Ok::<_, Infallible>(
                Event::default().data(snapshot.clone()),
            )]);
            async move { rbee_jobs::sse(first.chain(stream::pending())) }
        }),
    );
    let registry = follow(hive.layer(rbee_jobs::protocol_layer("test"))).await;
    registry.online().changed().await.unwrap();
    for second in 0..600 {
        assert!(registry.is_online("pc"), "gone after {second} s");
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
    let registry = follow(Router::new().route("/v1/state/stream", get(answer))).await;
    asked.notified().await;
    sleep(Duration::from_millis(300)).await;
    assert!(!registry.is_online("pc"));
}

/// The address of a hive with one ready worker, whose streams end with `end`
async fn hive_with(worker: &str, end: CancellationToken) -> String {
    let worker = WorkerInfo {
        id: worker.into(),
        kind: WorkerKind::Llm,
        backend: Backend::Cpu,
        device: 0,
        model: "llama".into(),
        state: WorkerState::Ready,
        active: 0,
        job_id: None,
        reason: None,
    };
    let snapshot = serde_json::to_string(&HiveSnapshot { devices: vec![], workers: vec![worker] }).unwrap();
    let answer = move || {
        let first = stream::iter([Ok::<_, Infallible>(Event::default().data(snapshot.clone()))]);
        let events = first.chain(stream::pending()).take_until(end.clone().cancelled_owned());
        async move { rbee_jobs::sse(events) }
    };
    serve(Router::new().route("/v1/state/stream", get(answer)).layer(rbee_jobs::protocol_layer("test"))).await
}

#[tokio::test(start_paused = true)]
async fn a_hive_at_a_new_address_is_no_longer_followed_at_the_old_one() {
    let registry = Arc::new(TelemetryRegistry::new());
    let subscriber = subscriber(&registry);
    let best = || registry.find_best_worker_for_model("llama").map(|(_, worker)| worker.id);
    let mut online = registry.online();

    let end = CancellationToken::new();
    let (old, new) = (hive_with("old", end.clone()).await, hive_with("new", CancellationToken::new()).await);
    subscriber.follow("pc".into(), old.clone());
    online.changed().await.unwrap();
    assert_eq!(best(), Ok("old".into()));

    // Twice, before the task of the first call has run
    subscriber.follow("pc".into(), old);
    subscriber.follow("pc".into(), new);
    online.wait_for(|_| best() == Ok("new".into())).await.unwrap();
    end.cancel();
    for second in 0..30 {
        assert_eq!(best(), Ok("new".into()), "after {second} s");
        sleep(Duration::from_secs(1)).await;
    }
}
