//! The queen against hives that are small HTTP servers

use super::*;
use axum::{
    extract::Request,
    http::{header::AUTHORIZATION, StatusCode},
    response::{sse::Event, IntoResponse, Response},
    routing::get,
    serve::ListenerExt,
    Router,
};
use futures::stream;
use rbee_contract::{Backend, HiveSnapshot, MachineSource, WorkerInfo, WorkerKind, WorkerState};
use std::convert::Infallible;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use tokio::net::TcpListener;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

/// The list, as a test changes it
type List = Arc<Mutex<Vec<Machine>>>;

fn machine(name: &str, url: &str) -> Machine {
    let address = Ok(Address { url: url.into(), token: Some("made-up".into()) });
    Machine { name: name.into(), address, ssh: None, source: MachineSource::File }
}

fn follow(machines: Vec<Machine>) -> (Machines, List) {
    let list = List::new(Mutex::new(machines));
    let read = list.clone();
    (Machines::follow(move || Ok(read.lock().unwrap().clone())).unwrap(), list)
}

/// Serve this hive on a free port, or on `port`; returns its address.
async fn serve_on(port: u16, hive: Router) -> String {
    let listener = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    // A small packet must not wait for the acknowledgement of the last one: a paused clock runs away in the meantime.
    let listener = listener.tap_io(|connection| connection.set_nodelay(true).unwrap());
    tokio::spawn(async move { axum::serve(listener, hive).await.unwrap() });
    url
}

async fn serve(hive: Router) -> String {
    serve_on(0, hive).await
}

/// A hive that answers a question for its state with `answer`
fn answering<R: IntoResponse + 'static>(answer: impl Fn(Request) -> R + Clone + Send + Sync + 'static) -> Router {
    let answer = move |request: Request| {
        let answer = answer(request).into_response();
        async move { answer }
    };
    Router::new().route("/v1/state/stream", get(answer))
}

fn versioned(hive: Router) -> Router {
    hive.layer(rbee_jobs::protocol_layer())
}

/// The state of a hive with one ready worker, and after that only what keeps the stream alive until `end`
fn state_with(worker: &str, end: CancellationToken) -> Response {
    let worker = WorkerInfo {
        id: worker.into(),
        kind: WorkerKind::Llm,
        backend: Backend::Cpu,
        device: 0,
        model: "llama".into(),
        state: WorkerState::Ready,
        asleep: false,
        active: 0,
        job_id: None,
        reason: None,
    };
    let snapshot = serde_json::to_string(&HiveSnapshot { devices: vec![], models: vec![], workers: vec![worker], installed: vec![] }).unwrap();
    let first = stream::iter([Ok::<_, Infallible>(Event::default().data(snapshot))]);
    rbee_jobs::sse(first.chain(stream::pending()).take_until(end.cancelled_owned())).into_response()
}

/// Counts the connections of a hive that are open now, and all there were
#[derive(Clone, Default)]
struct Connections {
    all: Arc<AtomicUsize>,
    open: Arc<AtomicUsize>,
}

struct Open(Arc<AtomicUsize>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A hive with one ready worker
fn hive_with(worker: &'static str, connections: Connections) -> Router {
    versioned(answering(move |_| {
        connections.all.fetch_add(1, Ordering::SeqCst);
        connections.open.fetch_add(1, Ordering::SeqCst);
        let open = Open(connections.open.clone());
        let events = state_with(worker, CancellationToken::new()).into_body().into_data_stream();
        // Dropped with the stream
        let events = events.inspect(move |_| {
            let _ = &open;
        });
        ([("content-type", "text/event-stream")], axum::body::Body::from_stream(events))
    }))
}

/// What each machine is now: "gpu: online w", "mac: offline not running"
fn tell(known: &KnownMachines) -> Vec<String> {
    let state = |state| match state {
        MachineState::Connecting => "connecting".to_string(),
        MachineState::Online { snapshot, .. } => {
            let ids: Vec<String> = snapshot.workers.into_iter().map(|worker| worker.id).collect();
            format!("online {}", ids.join(","))
        }
        MachineState::Offline { reason } => format!("offline {reason}"),
    };
    let QueenSnapshot { machines } = snapshot(known);
    machines.into_iter().map(|machine| format!("{}: {}", machine.name, state(machine.state))).collect()
}

/// Wait until the machines are as told.
async fn until(machines: &Machines, expected: &[&str]) {
    let mut watch = machines.watch();
    let reached = timeout(Duration::from_secs(120), watch.wait_for(|known| tell(known) == expected)).await.is_ok();
    assert!(reached, "expected {expected:?}, found {:?}", tell(&machines.watch().borrow()));
}

/// Why the queen can not follow the hive at `url`
async fn offline_reason(url: &str) -> String {
    let (machines, _) = follow(vec![machine("gpu", url)]);
    let mut watch = machines.watch();
    let known = timeout(Duration::from_secs(60), async {
        let offline = |known: &KnownMachines| matches!(known["gpu"].state, MachineState::Offline { .. });
        watch.wait_for(offline).await.unwrap().values().next().unwrap().state.clone()
    });
    match known.await.expect("it is not offline") {
        MachineState::Offline { reason } => reason,
        other => panic!("{other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn a_hive_that_starts_after_the_queen_appears() {
    let port = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
    let (machines, _) = follow(vec![machine("gpu", &format!("http://127.0.0.1:{port}"))]);
    assert_eq!(tell(&machines.watch().borrow()), ["gpu: connecting"]);
    sleep(Duration::from_secs(100)).await;
    let told = tell(&machines.watch().borrow());
    assert!(told[0].starts_with("gpu: offline ") && told[0].contains("refused"), "{told:?}");

    serve_on(port, hive_with("w", Connections::default())).await;
    until(&machines, &["gpu: online w"]).await;
}

#[tokio::test(start_paused = true)]
async fn a_restarted_queen_sees_a_running_hive() {
    let url = serve(hive_with("w", Connections::default())).await;
    for _ in 0..2 {
        until(&follow(vec![machine("gpu", &url)]).0, &["gpu: online w"]).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_hive_that_is_not_running_is_told_and_followed_once_it_runs() {
    let local = Machine { source: MachineSource::Local, ..machine("localhost", "") };
    let stopped = Err(JobError::new(ErrorCode::Unavailable, "The hive does not run"));
    let (machines, list) = follow(vec![Machine { address: stopped, ..local.clone() }]);
    assert_eq!(tell(&machines.watch().borrow()), ["localhost: offline not running"]);
    assert_eq!(machines.client("localhost").unwrap_err().code, ErrorCode::Unavailable);

    let url = serve(hive_with("w", Connections::default())).await;
    *list.lock().unwrap() = vec![Machine { address: Ok(Address { url, token: None }), ..local }];
    until(&machines, &["localhost: online w"]).await;
    assert!(machines.client("localhost").is_ok());
}

#[tokio::test(start_paused = true)]
async fn a_hive_at_a_new_address_is_no_longer_followed_at_the_old_one() {
    let (before, after) = (Connections::default(), Connections::default());
    let old = serve(hive_with("old", before.clone())).await;
    let new = serve(hive_with("new", after.clone())).await;
    let (machines, list) = follow(vec![machine("gpu", &old)]);
    until(&machines, &["gpu: online old"]).await;

    *list.lock().unwrap() = vec![machine("gpu", &new)];
    until(&machines, &["gpu: online new"]).await;
    for second in 0..60 {
        assert_eq!(tell(&machines.watch().borrow()), ["gpu: online new"], "after {second} s");
        sleep(Duration::from_secs(1)).await;
    }
    assert_eq!((before.all.load(Ordering::SeqCst), before.open.load(Ordering::SeqCst)), (1, 0));
    assert_eq!(after.all.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn reading_the_list_again_keeps_the_connections() {
    let (a, b) = (Connections::default(), Connections::default());
    let list = vec![
        machine("a", &serve(hive_with("w", a.clone())).await),
        machine("b", &serve(hive_with("w", b.clone())).await),
    ];
    let (machines, list) = follow(list);
    // Workers of the same name stay apart
    until(&machines, &["a: online w", "b: online w"]).await;
    // The queen does not use this name.
    list.lock().unwrap()[0].ssh = Some("box".into());
    // Ten times, and longer than an idle hive may be silent
    sleep(10 * RELOAD + Duration::from_secs(1)).await;
    assert_eq!(tell(&machines.watch().borrow()), ["a: online w", "b: online w"]);
    for hive in [a, b] {
        assert_eq!((hive.all.load(Ordering::SeqCst), hive.open.load(Ordering::SeqCst)), (1, 1));
    }
}

#[tokio::test(start_paused = true)]
async fn a_removed_machine_disappears_and_a_new_one_appears() {
    let (a, b) = (Connections::default(), Connections::default());
    let (first, second) = (serve(hive_with("w", a.clone())).await, serve(hive_with("w", b)).await);
    let (machines, list) = follow(vec![machine("a", &first)]);
    until(&machines, &["a: online w"]).await;
    *list.lock().unwrap() = vec![machine("b", &second)];
    until(&machines, &["b: online w"]).await;
    sleep(Duration::from_secs(60)).await;
    assert_eq!((a.all.load(Ordering::SeqCst), a.open.load(Ordering::SeqCst)), (1, 0));
    assert_eq!(machines.client("a").unwrap_err().code, ErrorCode::Unavailable);
}

#[tokio::test(start_paused = true)]
async fn a_list_that_can_not_be_read_keeps_the_last_one() {
    let url = serve(hive_with("w", Connections::default())).await;
    let broken = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let is_broken = broken.clone();
    let load = move || match is_broken.load(Ordering::SeqCst) {
        true => anyhow::bail!("machines.json: made up"),
        false => Ok(vec![machine("gpu", &url)]),
    };
    let machines = Machines::follow(load.clone()).unwrap();
    until(&machines, &["gpu: online w"]).await;
    broken.store(true, Ordering::SeqCst);
    sleep(3 * RELOAD).await;
    assert_eq!(tell(&machines.watch().borrow()), ["gpu: online w"]);
    assert!(Machines::follow(load).is_err());
}

#[tokio::test(start_paused = true)]
async fn a_lost_hive_takes_its_workers_along() {
    let end = CancellationToken::new();
    let ends = end.clone();
    let url = serve(versioned(answering(move |_| state_with("w", ends.clone())))).await;
    let (machines, _) = follow(vec![machine("gpu", &url)]);
    until(&machines, &["gpu: online w"]).await;
    let mut watch = machines.watch();
    watch.mark_unchanged();
    end.cancel();
    watch.changed().await.unwrap();
    assert_eq!(tell(&watch.borrow()), ["gpu: offline closed the connection"]);
}

#[tokio::test(start_paused = true)]
async fn a_silent_hive_is_offline() {
    // Takes the connection and says nothing
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let mut open = vec![];
        loop {
            open.push(listener.accept().await.unwrap());
        }
    });
    assert_eq!(offline_reason(&url).await, "no answer in 15 s");

    // Answers, and then sends nothing or one state
    for states in [0, 1] {
        let snapshot = format!("data: {}\n\n", r#"{"devices": [], "models": [], "workers": [], "installed": []}"#);
        let answer = move |_| {
            let states = stream::iter(vec![Ok::<_, Infallible>(snapshot.clone()); states]);
            axum::body::Body::from_stream(states.chain(stream::pending()))
        };
        let url = serve(versioned(answering(answer))).await;
        assert_eq!(offline_reason(&url).await, "no data for 30 s");
    }
}

#[tokio::test]
async fn a_hive_that_can_not_be_used_tells_why() {
    let asks_token = |request: Request| {
        let known = request.headers().get(AUTHORIZATION).is_some_and(|token| token == "Bearer other");
        if known { StatusCode::OK } else { StatusCode::UNAUTHORIZED }
    };
    assert_eq!(offline_reason(&serve(versioned(answering(asks_token))).await).await, "refused the token");

    let unreadable = |_| "data: {\"devices\": 1}\n\n".to_string();
    let reason = offline_reason(&serve(versioned(answering(unreadable))).await).await;
    assert!(reason.starts_with("sent a state that can not be read: "), "{reason}");

    let older = |_| [("x-rbee-protocol", "0"), ("x-rbee-version", "0.0.9")];
    let reason = offline_reason(&serve(answering(older)).await).await;
    assert!(reason.contains("hive 'gpu' is version 0.0.9"), "{reason}");
    assert!(reason.contains("rbee hive install gpu"), "{reason}");

    let reason = offline_reason(&serve(answering(|_| "hello")).await).await;
    assert_eq!(reason, "something else answers there (200 OK)");
}

#[tokio::test]
async fn a_hive_without_a_token_in_the_list_asks_for_one() {
    let url = serve(versioned(answering(|_| StatusCode::UNAUTHORIZED))).await;
    let (machines, _) = follow(vec![Machine { address: Ok(Address { url, token: None }), ..machine("gpu", "") }]);
    until(&machines, &["gpu: offline asks for a token"]).await;
}
