//! Inferences through the queen, from both kinds of client: client → queen → hive.
//!
//! A hive is a small HTTP server with the job API of the real one.

use axum::http::StatusCode;
use axum::{response::sse::Event, routing::{get, post}, serve::ListenerExt, Router};
use futures::{future::join_all, stream, StreamExt};
use queen_rbee::{app, Machines, QueenState};
use rbee_contract::{
    Backend, ChatMessage, ErrorCode, Finish, HiveOperation, HiveSnapshot, InferReport, InferRequest, Input, JobError,
    JobEvent, MachineSource, MachineState, QueenRequest, QueenSnapshot, Role, Sampling, WorkerInfo, WorkerKind,
    WorkerState,
};
use rbee_daemon::{Address, Machine, Settings};
use rbee_jobs::{protocol_layer, routes, Cancel, ClientError, JobClient, JobCtx, Jobs, Policy, RemoteJob};
use serde_json::{json, Value};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

const MODEL: &str = "test-model";
const WORKER: &str = "cpu0-1a2b";
const REPORT: InferReport = InferReport { finish: Finish::Stop, prompt_tokens: 5, completion_tokens: 3 };

/// What the worker of a hive does with a request: first these tokens
#[derive(Clone)]
struct Answer(&'static [&'static str], Then);

#[derive(Clone)]
enum Then {
    Ends(Finish),
    Fails(ErrorCode),
    /// Nothing until it is cancelled
    Waits,
}

const HELLO_WORLD: Answer = Answer(&["Hello", ",", " world"], Then::Ends(Finish::Stop));

#[derive(Clone)]
struct FakeHive {
    url: String,
    jobs: Jobs,
    /// Requests its worker received
    requests: Arc<Mutex<Vec<InferRequest>>>,
    /// Fires when a request was cancelled
    cancelled: CancellationToken,
    /// One for each token that may be sent
    may_send: Arc<Semaphore>,
}

async fn work(answer: Answer, hive: FakeHive, ctx: JobCtx) -> anyhow::Result<InferReport> {
    let Answer(tokens, then) = answer;
    for token in tokens {
        hive.may_send.acquire().await?.forget();
        ctx.token(*token);
    }
    match then {
        Then::Ends(finish) => Ok(InferReport { finish, ..REPORT }),
        Then::Fails(code) => Err(JobError::new(code, "made up").into()),
        Then::Waits => {
            ctx.cancel.cancelled().await;
            hive.cancelled.cancel();
            anyhow::bail!("cancelled")
        }
    }
}

impl FakeHive {
    async fn new(answer: Answer) -> Self {
        let mut hive = Self {
            url: String::new(),
            jobs: Jobs::default(),
            requests: Default::default(),
            cancelled: CancellationToken::new(),
            may_send: Arc::new(Semaphore::new(1000)),
        };
        let worker = hive.clone();
        hive.url = serve_hive(routes(hive.jobs.clone(), move |operation: HiveOperation| {
            let HiveOperation::Infer { worker_id, request } = operation else { panic!("{operation:?}") };
            assert_eq!(worker_id, WORKER);
            worker.requests.lock().unwrap().push(request);
            let (answer, hive) = (answer.clone(), worker.clone());
            worker.jobs.start(Policy::WhileWatched, |ctx| work(answer, hive, ctx))
        }), &[WORKER])
        .await;
        hive
    }

    fn asked(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    async fn until_cancelled(&self) {
        timeout(Duration::from_secs(5), self.cancelled.cancelled()).await.expect("the worker goes on");
    }
}

async fn serve(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    // A small packet must not wait for the acknowledgement of the last one: a paused clock runs away in the meantime.
    let listener = listener.tap_io(|connection| connection.set_nodelay(true).unwrap());
    let router = router.into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{addr}")
}

/// Serve a hive with these job routes, these ready workers and one that loads.
async fn serve_hive(jobs: Router, ready: &[&str]) -> String {
    let worker = |id: &str| WorkerInfo {
        id: id.into(),
        kind: WorkerKind::Llm,
        backend: Backend::Cpu,
        device: 0,
        model: MODEL.into(),
        state: WorkerState::Ready,
        asleep: false,
        active: 0,
        job_id: None,
        reason: None,
    };
    let loading = WorkerInfo { model: "other".into(), state: WorkerState::Starting, ..worker("cpu0-ffff") };
    let workers = ready.iter().map(|id| worker(id)).chain([loading]).collect();
    let snapshot = serde_json::to_string(&HiveSnapshot { devices: vec![], models: vec![], workers, installed: vec![] }).unwrap();
    let state = move || {
        let first = stream::iter([Ok::<_, Infallible>(Event::default().data(snapshot.clone()))]);
        async move { rbee_jobs::sse(first.chain(stream::pending())) }
    };
    serve(jobs.route("/v1/state/stream", get(state)).layer(protocol_layer())).await
}

/// A queen with the machines "a", "b" and so on at these addresses, once all are connected
async fn queen_of(urls: &[&str]) -> JobClient {
    queen_until(urls, CancellationToken::new()).await
}

fn machine(name: impl Into<String>, url: &str) -> Machine {
    let address = Ok(Address { url: url.to_string(), token: None });
    Machine { name: name.into(), address, ssh: None, source: MachineSource::File }
}

/// [`queen_of`], which stops when `stopping` fires
async fn queen_until(urls: &[&str], stopping: CancellationToken) -> JobClient {
    let list = ('a'..).zip(urls).map(|(name, url)| machine(name, url)).collect();
    let queen = queen_with(&List::new(Mutex::new(list)), stopping).await;
    let (_, states) = queen.events("/v1/state/stream").await.unwrap();
    let online = states.any(|state| async move {
        let QueenSnapshot { machines } = serde_json::from_str(&state.unwrap().data).unwrap();
        machines.iter().all(|machine| matches!(machine.state, MachineState::Online { .. }))
    });
    assert!(timeout(Duration::from_secs(10), online).await.expect("the hives are not connected"));
    queen
}

/// The list of machines, as a test changes it
type List = Arc<Mutex<Vec<Machine>>>;

/// A queen that was just started with this list
async fn queen_with(list: &List, stopping: CancellationToken) -> JobClient {
    let list = list.clone();
    let machines = Machines::follow(move || Ok(list.lock().unwrap().clone())).unwrap();
    let settings = Settings {
        port: 0,
        bind: "127.0.0.1".parse().unwrap(),
        token: None,
        allowed_origins: vec![],
        trusted_hosts: vec![],
    };
    JobClient {
        http: JobClient::http(),
        base_url: serve(app(&settings, QueenState::new(machines, stopping), Jobs::default())).await,
        token: None,
        name: "queen".into(),
        update: "update".into(),
    }
}

/// A queen with one hive for each answer
async fn setup<const N: usize>(answers: [Answer; N]) -> (JobClient, [FakeHive; N]) {
    let hives = join_all(answers.map(FakeHive::new)).await;
    let urls: Vec<&str> = hives.iter().map(|hive| hive.url.as_str()).collect();
    let queen = queen_of(&urls).await;
    (queen, hives.try_into().ok().unwrap())
}

fn infer_on(machine: Option<&str>, worker: Option<&str>) -> QueenRequest {
    QueenRequest::Infer {
        request: InferRequest {
            model: MODEL.into(),
            input: Input::Prompt { prompt: "Say hello".into() },
            sampling: Sampling { max_tokens: Some(16), temperature: Some(0.0), ..Default::default() },
        },
        hive_id: machine.map(str::to_string),
        worker_id: worker.map(str::to_string),
    }
}

/// The text and the report of an answer, or why there is none
type Outcome = (String, Result<InferReport, ClientError>);

async fn read(job: RemoteJob) -> Outcome {
    let mut text = String::new();
    let on_event = |event| {
        if let JobEvent::Token { text: token } = event {
            text.push_str(&token);
        }
    };
    let report = timeout(Duration::from_secs(60), job.finish(on_event)).await.expect("the job did not finish");
    (text, report)
}

/// Ask as `rbee infer` does.
async fn infer(queen: &JobClient) -> Outcome {
    read(queen.start(&infer_on(None, None)).await.unwrap()).await
}

fn failure((_, report): Outcome) -> JobError {
    match report {
        Err(ClientError::Failed(error)) => error,
        other => panic!("not failed: {other:?}"),
    }
}

/// A chat request with these fields besides
fn chat_body(stream: bool, more: Value) -> Value {
    let mut body = json!({
        "model": MODEL,
        "stream": stream,
        "messages": [{"role": "user", "content": "Say hello"}],
    });
    body.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    body
}

async fn chat(queen: &JobClient, body: &Value) -> reqwest::Response {
    queen.http.post(format!("{}/v1/chat/completions", queen.base_url)).json(body).send().await.unwrap()
}

async fn chat_json(queen: &JobClient, body: &Value) -> (u16, Value) {
    let answer = chat(queen, body).await;
    (answer.status().as_u16(), answer.json().await.unwrap())
}

/// The status of an OpenAI stream, what it gave, and whether it ended with `[DONE]`
async fn chat_stream(queen: &JobClient, more: Value) -> (u16, Vec<Value>, bool) {
    let answer = chat(queen, &chat_body(true, more)).await;
    let status = answer.status().as_u16();
    let text = timeout(Duration::from_secs(60), answer.text()).await.expect("the stream is still open").unwrap();
    let mut data: Vec<&str> = text.lines().filter_map(|line| line.strip_prefix("data: ")).collect();
    let done = data.last() == Some(&"[DONE]");
    if done {
        data.pop();
    }
    (status, data.iter().map(|data| serde_json::from_str(data).unwrap()).collect(), done)
}

fn content(chunks: &[Value]) -> String {
    chunks.iter().filter_map(|chunk| chunk["choices"][0]["delta"]["content"].as_str()).collect()
}

#[tokio::test]
async fn an_answer_goes_from_worker_to_client() {
    let (queen, [hive]) = setup([HELLO_WORLD]).await;
    assert_eq!(infer(&queen).await, ("Hello, world".into(), Ok(REPORT)));
    let QueenRequest::Infer { request, .. } = infer_on(None, None) else { unreachable!() };
    assert_eq!(*hive.requests.lock().unwrap(), [request]);
}

#[tokio::test]
async fn parallel_requests_are_shared_equally() {
    let waits = Answer(&["x"], Then::Waits);
    let (queen, [a, b]) = setup([waits.clone(), waits]).await;
    let ask = |number| {
        let queen = queen.clone();
        async move {
            if number % 2 == 0 {
                let mut job = queen.start(&infer_on(None, None)).await.unwrap();
                job.next().await.unwrap();
                (Some(job), None)
            } else {
                // Its headers come with the first token
                (None, Some(chat(&queen, &chat_body(true, json!({}))).await))
            }
        }
    };
    let _open = timeout(Duration::from_secs(20), join_all((0..20).map(ask))).await.expect("no answer");
    assert_eq!((a.asked(), b.asked()), (10, 10));
}

#[tokio::test]
async fn a_hive_that_stops_before_the_first_token_is_replaced() {
    let (queen, [a, b]) = setup([Answer(&[], Then::Waits), HELLO_WORLD]).await;
    let stop_when_asked = async {
        while a.asked() == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        a.jobs.shutdown().await;
    };
    let (answer, ()) = tokio::join!(infer(&queen), stop_when_asked);
    assert_eq!(answer, ("Hello, world".into(), Ok(REPORT)));
    assert_eq!((a.asked(), b.asked()), (1, 1));
    // It still is on the list, refuses new jobs, and is tried each time
    let (status, body) = chat_json(&queen, &chat_body(false, json!({}))).await;
    assert_eq!((status, &body["choices"][0]["message"]["content"]), (200, &json!("Hello, world")));
    let (status, chunks, done) = chat_stream(&queen, json!({})).await;
    assert_eq!((status, content(&chunks), done), (200, "Hello, world".into(), true));
    assert_eq!((a.asked(), b.asked()), (3, 3));
}

#[tokio::test(start_paused = true)]
async fn a_hive_that_is_lost_before_the_first_token_is_replaced() {
    let empty = || async { [("content-type", "text/event-stream")] };
    let accepted = || async { axum::Json(json!({"job_id": "job-1", "sse_url": "/v1/jobs/job-1/stream"})) };
    let cut = Router::new().route("/v1/jobs", post(accepted)).route("/v1/jobs/job-1/stream", get(empty));
    let b = FakeHive::new(HELLO_WORLD).await;
    let queen = queen_of(&[&serve_hive(cut, &[WORKER]).await, &b.url]).await;
    assert_eq!(infer(&queen).await, ("Hello, world".into(), Ok(REPORT)));
}

#[tokio::test(start_paused = true)]
async fn a_hive_that_can_not_be_used_is_left_out_with_all_its_workers() {
    let silent = post(std::future::pending::<()>);
    let refuses = post(|| async { StatusCode::UNAUTHORIZED });
    for jobs in [silent, refuses] {
        let a = serve_hive(Router::new().route("/v1/jobs", jobs), &["cpu0-1", "cpu0-2", "cpu0-3"]).await;
        let b = FakeHive::new(HELLO_WORLD).await;
        let queen = queen_of(&[&a, &b.url]).await;
        assert_eq!(infer(&queen).await, ("Hello, world".into(), Ok(REPORT)));
    }
}

#[tokio::test]
async fn a_worker_that_fails_is_replaced_by_another_one_of_its_hive() {
    let jobs = Jobs::default();
    let hive = routes(jobs.clone(), move |operation: HiveOperation| {
        let HiveOperation::Infer { worker_id, .. } = operation else { panic!("{operation:?}") };
        jobs.start(Policy::WhileWatched, move |_| async move {
            anyhow::ensure!(worker_id == "cpu0-2", JobError::new(ErrorCode::Unavailable, "made up"));
            Ok(REPORT)
        })
    });
    let queen = queen_of(&[&serve_hive(hive, &["cpu0-1", "cpu0-2"]).await]).await;
    assert_eq!(infer(&queen).await, (String::new(), Ok(REPORT)));
}

#[tokio::test]
async fn a_hive_that_stops_after_the_first_token_is_an_error_for_both_clients() {
    let after_token = Answer(&["partial"], Then::Waits);
    let stopped = "The program that ran this job stopped before it was done.";

    let (queen, [a, b]) = setup([after_token.clone(), HELLO_WORLD]).await;
    let mut job = queen.start(&infer_on(None, None)).await.unwrap();
    assert_eq!(job.next().await.unwrap(), Some(JobEvent::Token { text: "partial".into() }));
    a.jobs.shutdown().await;
    assert_eq!(failure(read(job).await), JobError::new(ErrorCode::Unavailable, stopped));
    assert_eq!((a.asked(), b.asked()), (1, 0));

    for stream in [true, false] {
        let (queen, [a, b]) = setup([after_token.clone(), HELLO_WORLD]).await;
        let stop_after_token = async {
            while a.may_send.available_permits() == 1000 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            a.jobs.shutdown().await;
        };
        let error = if stream {
            let ((status, mut chunks, done), ()) = tokio::join!(chat_stream(&queen, json!({})), stop_after_token);
            assert_eq!((status, content(&chunks), done), (200, "partial".into(), false));
            assert!(chunks.iter().all(|chunk| chunk["choices"][0]["finish_reason"].is_null()), "{chunks:?}");
            chunks.pop().unwrap()
        } else {
            let body = chat_body(false, json!({}));
            let ((status, error), ()) = tokio::join!(chat_json(&queen, &body), stop_after_token);
            assert_eq!(status, 503);
            error
        };
        let expected = json!({"message": stopped, "type": "server_error", "param": null, "code": null});
        assert_eq!(error, json!({"error": expected}));
        assert_eq!((a.asked(), b.asked()), (1, 0));
    }
}

#[tokio::test]
async fn only_a_failure_that_another_worker_may_not_have_is_tried_again() {
    for (code, asked, status) in [
        (ErrorCode::InvalidRequest, [1, 0, 0, 0], 400),
        (ErrorCode::NotFound, [1, 0, 0, 0], 404),
        (ErrorCode::Conflict, [1, 0, 0, 0], 409),
        (ErrorCode::Unavailable, [1, 1, 1, 0], 503),
        (ErrorCode::Internal, [1, 1, 1, 0], 500),
    ] {
        let fails = || Answer(&[], Then::Fails(code));
        let (queen, hives) = setup([fails(), fails(), fails(), fails()]).await;
        assert_eq!(failure(infer(&queen).await), JobError::new(code, "made up"));
        assert_eq!(hives.each_ref().map(FakeHive::asked), asked, "{code:?}");
        for stream in [true, false] {
            let (found, body) = chat_json(&queen, &chat_body(stream, json!({}))).await;
            assert_eq!((found, &body["error"]["message"]), (status, &json!("made up")), "{code:?}");
        }
    }
    let (queen, [a, b]) = setup([Answer(&["x"], Then::Fails(ErrorCode::Internal)), HELLO_WORLD]).await;
    let (text, report) = infer(&queen).await;
    assert_eq!((text.as_str(), report), ("x", Err(ClientError::Failed(JobError::new(ErrorCode::Internal, "made up")))));
    assert_eq!((a.asked(), b.asked()), (1, 0));
}

#[tokio::test]
async fn the_machine_and_worker_that_were_asked_for_are_taken_or_refused() {
    let (queen, [a, b]) = setup([HELLO_WORLD, HELLO_WORLD]).await;
    for (machine, worker) in [(Some("b"), None), (Some("b"), Some(WORKER))] {
        read(queen.start(&infer_on(machine, worker)).await.unwrap()).await.1.unwrap();
    }
    assert_eq!((a.asked(), b.asked()), (0, 2));
    for (machine, worker) in [(Some("c"), None), (None, Some("cpu9-0000")), (Some("b"), Some("cpu0-ffff"))] {
        let error = failure(read(queen.start(&infer_on(machine, worker)).await.unwrap()).await);
        assert_eq!(error.code, ErrorCode::NotFound, "{error}");
    }
    assert_eq!((a.asked(), b.asked()), (0, 2));
}

#[tokio::test]
async fn a_queen_that_just_started_answers() {
    let hive = FakeHive::new(HELLO_WORLD).await;
    let list = List::new(Mutex::new(vec![machine("a", &hive.url)]));
    let queen = queen_with(&list, CancellationToken::new()).await;
    assert_eq!(infer(&queen).await, ("Hello, world".into(), Ok(REPORT)));
}

#[tokio::test(start_paused = true)]
async fn a_hive_that_was_off_for_long_answers_once_it_runs() {
    let hive = FakeHive::new(HELLO_WORLD).await;
    let address = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
    for openai in [false, true] {
        let list = List::new(Mutex::new(vec![machine("a", &format!("http://{address}"))]));
        let queen = queen_with(&list, CancellationToken::new()).await;
        // Now it is tried only each 30 s.
        tokio::time::sleep(Duration::from_secs(100)).await;

        let listener = TcpListener::bind(address).await.unwrap();
        let to = hive.url.trim_start_matches("http://").to_string();
        let runs = tokio::spawn(async move {
            let mut connections = tokio::task::JoinSet::new();
            loop {
                let mut from = listener.accept().await.unwrap().0;
                let mut to = TcpStream::connect(&to).await.unwrap();
                connections.spawn(async move { tokio::io::copy_bidirectional(&mut from, &mut to).await });
            }
        });
        tokio::time::resume();
        if openai {
            assert_eq!(chat_json(&queen, &chat_body(false, json!({}))).await.0, 200);
        } else {
            assert_eq!(infer(&queen).await, ("Hello, world".into(), Ok(REPORT)));
        }
        runs.abort();
        let _ = runs.await;
        tokio::time::pause();
    }
}

#[tokio::test]
async fn a_machine_that_is_new_on_the_list_answers_at_once() {
    let hives = [FakeHive::new(HELLO_WORLD).await, FakeHive::new(HELLO_WORLD).await];
    let other = serve_hive(Router::new(), &[]).await;
    let stopped = Err(JobError::new(ErrorCode::Unavailable, "The hive does not run"));
    let localhost = Machine { address: stopped, source: MachineSource::Local, ..machine("localhost", "") };
    let list = List::new(Mutex::new(vec![machine("a", &other), localhost]));
    let queen = queen_with(&list, CancellationToken::new()).await;
    assert_eq!(failure(infer(&queen).await).code, ErrorCode::NotFound);

    list.lock().unwrap()[1].address = machine("", &hives[0].url).address;
    assert_eq!(infer(&queen).await, ("Hello, world".into(), Ok(REPORT)));
    list.lock().unwrap().push(machine("b", &hives[1].url));
    let answer = read(queen.start(&infer_on(Some("b"), None)).await.unwrap()).await;
    assert_eq!(answer, ("Hello, world".into(), Ok(REPORT)));
    assert_eq!(hives.each_ref().map(FakeHive::asked), [1, 1]);
}

#[tokio::test(start_paused = true)]
async fn a_machine_that_stays_off_is_waited_for_once_and_not_after_a_cancel() {
    let address = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
    let list = List::new(Mutex::new(vec![machine("a", &format!("http://{address}"))]));
    let queen = queen_with(&list, CancellationToken::new()).await;
    let start = tokio::time::Instant::now();
    let error = failure(infer(&queen).await);
    assert!(error.code == ErrorCode::Unavailable && error.message.contains("Not connected: a ("), "{error}");
    assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());

    tokio::time::resume();
    let mut job = queen.start(&infer_on(None, None)).await.unwrap();
    let cancel = timeout(Duration::from_secs(1), job.cancel()).await.expect("it goes on");
    assert_eq!(cancel.unwrap(), Cancel::Ended(JobEvent::Cancelled));
}

#[tokio::test(start_paused = true)]
async fn a_hive_that_does_not_run_on_this_machine_is_not_waited_for() {
    let stopped = Err(JobError::new(ErrorCode::Unavailable, "The hive does not run"));
    let localhost = Machine { address: stopped, source: MachineSource::Local, ..machine("localhost", "") };
    let queen = queen_with(&List::new(Mutex::new(vec![localhost])), CancellationToken::new()).await;
    let start = tokio::time::Instant::now();
    let error = failure(infer(&queen).await);
    assert!(error.code == ErrorCode::Unavailable && error.message.contains("localhost (not running)"), "{error}");
    assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
}

#[tokio::test]
async fn an_operation_for_a_hive_is_refused() {
    let (queen, _hives) = setup([HELLO_WORLD]).await;
    for operation in ["model_list", "worker_spawn", "anything"] {
        let error = queen.start(&json!({"operation": operation, "hive_id": "a", "model": MODEL})).await.err().unwrap();
        let ClientError::Refused { status: 400, message, .. } = error else { panic!("{error:?}") };
        assert!(message.contains("to the hive of the machine"), "{message}");
    }
}

#[tokio::test]
async fn cancelling_an_inference_stops_the_worker() {
    let (queen, [a]) = setup([Answer(&["partial"], Then::Waits)]).await;
    let mut job = queen.start(&infer_on(None, None)).await.unwrap();
    assert_eq!(job.next().await.unwrap(), Some(JobEvent::Token { text: "partial".into() }));
    assert_eq!(job.cancel().await.unwrap(), Cancel::Ended(JobEvent::Cancelled));
    assert!(a.cancelled.is_cancelled());

    // Also before the first token, and then no other worker is asked
    let (queen, [c, d]) = setup([Answer(&[], Then::Waits), HELLO_WORLD]).await;
    let mut job = queen.start(&infer_on(None, None)).await.unwrap();
    while c.asked() == 0 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(job.cancel().await.unwrap(), Cancel::Ended(JobEvent::Cancelled));
    assert!(c.cancelled.is_cancelled());
    assert_eq!(d.asked(), 0);
}

#[tokio::test]
async fn an_openai_client_that_goes_away_stops_the_worker_and_frees_its_place() {
    for (stream, tokens) in [(true, &["partial"][..]), (false, &["partial"]), (true, &[]), (false, &[])] {
        let (queen, [a, b]) = setup([Answer(tokens, Then::Waits), HELLO_WORLD]).await;
        // Ends without the rest of the answer, which never comes
        let body = chat_body(stream, json!({}));
        let _ = timeout(Duration::from_millis(300), async { chat(&queen, &body).await.text().await }).await;
        a.until_cancelled().await;
        assert_eq!((a.asked(), b.asked()), (1, 0));
        // With its place still taken the next request would go to the other one
        tokio::time::sleep(Duration::from_millis(100)).await;
        let next = tokio::spawn(async move { infer(&queen).await });
        while a.asked() + b.asked() == 1 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!((a.asked(), b.asked()), (2, 0));
        next.abort();
    }
}

#[tokio::test]
async fn each_token_is_sent_at_once() {
    let (queen, [hive]) = setup([HELLO_WORLD]).await;
    hive.may_send.forget_permits(1000);
    let mut job = queen.start(&infer_on(None, None)).await.unwrap();
    for token in HELLO_WORLD.0 {
        hive.may_send.add_permits(1);
        let event = timeout(Duration::from_secs(5), job.next()).await.expect("the token is held back").unwrap();
        assert_eq!(event, Some(JobEvent::Token { text: token.to_string() }));
    }
    drop(job);

    hive.may_send.add_permits(1);
    let mut answer = chat(&queen, &chat_body(true, json!({}))).await;
    let mut text = String::new();
    for (index, token) in HELLO_WORLD.0.iter().enumerate() {
        if index > 0 {
            hive.may_send.add_permits(1);
        }
        let expected = json!({ "content": token }).to_string();
        let arrives = async {
            while !text.contains(&expected) {
                text.push_str(std::str::from_utf8(&answer.chunk().await.unwrap().unwrap()).unwrap());
            }
        };
        timeout(Duration::from_secs(5), arrives).await.expect("the token is held back");
    }
}

/// As while a worker wakes up
#[tokio::test(start_paused = true)]
async fn an_openai_stream_opens_and_is_kept_alive_before_the_first_token() {
    let (queen, _hives) = setup([Answer(&[], Then::Waits)]).await;
    let body = chat_body(true, json!({}));
    let mut answer = timeout(Duration::from_secs(15), chat(&queen, &body)).await.expect("no headers");
    assert_eq!(answer.status(), 200);
    let mut text = String::new();
    let comes = async {
        while !text.contains("\n:") {
            text.push_str(std::str::from_utf8(&answer.chunk().await.unwrap().unwrap()).unwrap());
        }
    };
    timeout(Duration::from_secs(15), comes).await.expect("nothing comes");
}

#[tokio::test]
async fn a_job_tells_what_the_hive_does_before_the_first_token() {
    let jobs = Jobs::default();
    let starter = jobs.clone();
    let accept = move |_: HiveOperation| {
        starter.start(Policy::WhileWatched, |ctx| async move {
            ctx.progress("loads its model again");
            Ok(REPORT)
        })
    };
    let hive = serve_hive(routes(jobs, accept), &[WORKER]).await;
    let queen = queen_of(&[&hive]).await;
    let mut events = Vec::new();
    let job = queen.start(&infer_on(None, None)).await.unwrap();
    job.finish::<InferReport>(|event| events.push(event)).await.unwrap();
    assert_eq!(events[0], JobEvent::Progress { message: "loads its model again".into(), percent: None });
}

#[tokio::test(start_paused = true)]
async fn a_quiet_openai_stream_is_kept_alive() {
    let (queen, _hives) = setup([Answer(&["x"], Then::Waits)]).await;
    let mut answer = chat(&queen, &chat_body(true, json!({}))).await;
    let mut text = String::new();
    let comes = async {
        while !text.contains("\n:") {
            text.push_str(std::str::from_utf8(&answer.chunk().await.unwrap().unwrap()).unwrap());
        }
    };
    timeout(Duration::from_secs(15), comes).await.expect("nothing comes");
}

#[tokio::test]
async fn openai_lists_the_models_that_can_answer() {
    let (queen, _hives) = setup([HELLO_WORLD, HELLO_WORLD]).await;
    let body: Value = reqwest::get(format!("{}/v1/models", queen.base_url)).await.unwrap().json().await.unwrap();
    // Once, and not that of the worker that still loads
    assert_eq!((body["data"].as_array().unwrap().len(), &body["data"][0]["id"]), (1, &json!(MODEL)));
}

#[tokio::test]
async fn openai_answers_tell_how_they_ended_and_what_they_used() {
    let usage = json!({"prompt_tokens": 5, "completion_tokens": 3, "total_tokens": 8});
    for (finish, reason) in [(Finish::Stop, "stop"), (Finish::Length, "length")] {
        let (queen, [hive]) = setup([Answer(&["Hello", " world"], Then::Ends(finish))]).await;
        let (status, body) = chat_json(&queen, &chat_body(false, json!({}))).await;
        assert_eq!((status, &body["object"], &body["usage"]), (200, &json!("chat.completion"), &usage));
        let message = json!({"role": "assistant", "content": "Hello world"});
        assert_eq!(body["choices"], json!([{"index": 0, "message": message, "finish_reason": reason}]));

        let (_, chunks, done) = chat_stream(&queen, json!({})).await;
        assert_eq!((content(&chunks), done), ("Hello world".into(), true));
        assert_eq!(chunks[0]["choices"][0]["delta"]["role"], "assistant");
        assert_eq!(chunks.last().unwrap()["choices"][0]["finish_reason"], reason);
        assert!(chunks.iter().all(|chunk| chunk.get("usage").is_none()));

        let (_, mut chunks, done) = chat_stream(&queen, json!({"stream_options": {"include_usage": true}})).await;
        let last = chunks.pop().unwrap();
        assert_eq!((&last["usage"], &last["choices"], done), (&usage, &json!([]), true));
        assert_eq!(chunks.last().unwrap()["choices"][0]["finish_reason"], reason);
        assert!(chunks.iter().all(|chunk| chunk.get("usage") == Some(&Value::Null)));

        let messages = vec![ChatMessage { role: Role::User, content: "Say hello".into() }];
        let expected =
            InferRequest { model: MODEL.into(), input: Input::Messages { messages }, sampling: Sampling::default() };
        assert_eq!(hive.requests.lock().unwrap()[0], expected);
    }
}

#[tokio::test]
async fn an_answer_without_text_is_an_answer() {
    let (queen, _hives) = setup([Answer(&[], Then::Ends(Finish::Stop))]).await;
    assert_eq!(infer(&queen).await, (String::new(), Ok(REPORT)));
    let (status, body) = chat_json(&queen, &chat_body(false, json!({}))).await;
    assert_eq!((status, &body["choices"][0]["message"]["content"]), (200, &json!("")));
    let (status, chunks, done) = chat_stream(&queen, json!({})).await;
    assert_eq!((status, content(&chunks), done), (200, String::new(), true));
}

#[tokio::test]
async fn openai_errors_are_error_objects_with_a_status() {
    let (queen, [hive]) = setup([HELLO_WORLD]).await;
    let refused = |message: &str, param: Value, code: Value| {
        json!({"error": {"message": message, "type": "invalid_request_error", "param": param, "code": code}})
    };
    for stream in [true, false] {
        let unknown = chat_json(&queen, &chat_body(stream, json!({"model": "nope"}))).await;
        let message = "No worker runs for model 'nope'";
        assert_eq!(unknown, (404, refused(message, Value::Null, json!("model_not_found"))));
        assert_eq!(chat_json(&queen, &chat_body(stream, json!({"model": "other"}))).await.0, 503);
        let several = chat_json(&queen, &chat_body(stream, json!({"n": 2}))).await;
        assert_eq!(several, (400, refused("rbee does not support this value of 'n'", json!("n"), Value::Null)));
    }
    let url = format!("{}/v1/chat/completions", queen.base_url);
    for body in ["{", "[]", "{}", r#"{"model": 1, "messages": []}"#] {
        let request = queen.http.post(&url).header("content-type", "application/json").body(body);
        let answer = request.send().await.unwrap();
        assert_eq!(answer.status(), 400, "{body}");
        let error: Value = answer.json().await.unwrap();
        assert_eq!(error["error"]["type"], "invalid_request_error", "{body}");
        assert!(error["error"]["message"].is_string(), "{body}");
    }
    assert_eq!(hive.asked(), 0);
}

#[tokio::test]
async fn a_stop_of_the_queen_ends_all_streams_and_the_work_of_its_workers() {
    let hive = FakeHive::new(Answer(&["partial"], Then::Waits)).await;
    let stopping = CancellationToken::new();
    let queen = queen_until(&[&hive.url], stopping.clone()).await;
    let chat = chat(&queen, &chat_body(true, json!({}))).await;
    let state = reqwest::get(format!("{}/v1/state/stream", queen.base_url)).await.unwrap();

    stopping.cancel();

    let ends = async { (chat.text().await.unwrap(), state.text().await.unwrap()) };
    let (chat, state) = timeout(Duration::from_secs(5), ends).await.expect("a stream is still open");
    assert!(chat.contains(r#""message":"The queen is stopping""#) && !chat.contains("[DONE]"), "{chat}");
    hive.until_cancelled().await;
    assert_eq!(reqwest::get(format!("{}/v1/state/stream", queen.base_url)).await.unwrap().status(), 503);
    let state = state.lines().find_map(|line| line.strip_prefix("data: ")).unwrap();
    let QueenSnapshot { machines } = serde_json::from_str(state).unwrap();
    let MachineState::Online { version, snapshot } = &machines[0].state else { panic!("{machines:?}") };
    assert_eq!((machines[0].name.as_str(), version.as_str(), snapshot.workers.len()), ("a", env!("CARGO_PKG_VERSION"), 2));
}

/// The answer to an MCP request as a client of the version sends it
async fn mcp(queen: &JobClient, version: &str, method: &str, mut params: Value) -> Vec<Value> {
    if version == "2026-07-28" {
        params["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!(version);
        params["_meta"]["io.modelcontextprotocol/clientInfo"] = json!({"name": "test", "version": "1"});
        params["_meta"]["io.modelcontextprotocol/clientCapabilities"] = json!({});
    }
    let mut request = queen
        .http
        .post(format!("{}/v1/mcp", queen.base_url))
        .header("accept", "application/json, text/event-stream")
        .header("mcp-protocol-version", version)
        .header("mcp-method", method);
    if let Some(name) = params["name"].as_str() {
        request = request.header("mcp-name", name);
    }
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let answer = request.json(&body).send().await.unwrap();
    let status = answer.status();
    let text = answer.text().await.unwrap();
    assert_eq!(status, 200, "{text}");
    if let Ok(answer) = serde_json::from_str(&text) {
        return vec![answer];
    }
    let data = text.lines().filter_map(|line| line.strip_prefix("data:")).map(str::trim).filter(|data| !data.is_empty());
    data.map(|data| serde_json::from_str(data).unwrap()).collect()
}

/// The text that a tool gives, and whether that is an error
async fn call_tool(queen: &JobClient, version: &str, name: &str, arguments: Value) -> (String, bool) {
    let answers = mcp(queen, version, "tools/call", json!({"name": name, "arguments": arguments})).await;
    let result = &answers.last().unwrap()["result"];
    let content = result["content"].as_array().unwrap_or_else(|| panic!("{answers:?}"));
    let texts: Vec<&str> = content.iter().map(|part| part["text"].as_str().unwrap()).collect();
    (texts.join("\n"), result["isError"].as_bool().unwrap_or(false))
}

const MCP_VERSIONS: [&str; 3] = ["2025-06-18", "2025-11-25", "2026-07-28"];

#[tokio::test]
async fn an_mcp_client_of_each_version_sees_the_machines_and_asks_a_model() {
    let (queen, [hive]) = setup([HELLO_WORLD]).await;
    for (number, version) in (1..).zip(MCP_VERSIONS) {
        let tools = mcp(&queen, version, "tools/list", json!({})).await;
        let tools = tools.last().unwrap()["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().any(|tool| tool["name"] == "install_hive"), "{version}: {tools:?}");
        let (state, _) = call_tool(&queen, version, "status", json!({})).await;
        let state: QueenSnapshot = serde_json::from_str(&state).unwrap();
        assert!(matches!(&state.machines[0].state, MachineState::Online { snapshot, .. } if snapshot.workers[0].id == WORKER));

        let question = json!({"model": MODEL, "prompt": "Say hello", "system": "Be brief", "max_tokens": 9});
        assert_eq!(call_tool(&queen, version, "ask", question).await, ("Hello, world".into(), false), "{version}");
        let requests = hive.requests.lock().unwrap();
        assert_eq!(requests.len(), number);
        let message = |role, content: &str| ChatMessage { role, content: content.into() };
        let messages = vec![message(Role::System, "Be brief"), message(Role::User, "Say hello")];
        assert_eq!(requests[number - 1].input, Input::Messages { messages });
        assert_eq!(requests[number - 1].sampling, Sampling { max_tokens: Some(9), ..Default::default() });
    }
    for version in &MCP_VERSIONS[..2] {
        let hello = json!({"protocolVersion": version, "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}});
        let answer = mcp(&queen, version, "initialize", hello).await;
        assert_eq!(answer.last().unwrap()["result"]["protocolVersion"], **version);
    }
}

#[tokio::test]
async fn an_mcp_client_hears_why_a_tool_failed_and_that_an_answer_was_cut_off() {
    let (queen, [_hive]) = setup([Answer(&["Hel"], Then::Ends(Finish::Length))]).await;
    let ask = |model: &str| call_tool(&queen, MCP_VERSIONS[2], "ask", json!({"model": model, "prompt": "Hi"}));
    let (text, failed) = ask(MODEL).await;
    assert!(text.starts_with("Hel\n(Cut off after 3 tokens.") && !failed, "{text}");
    let (text, failed) = ask("no-model").await;
    assert!(text.contains("no-model") && failed, "{text}");
    let (text, failed) = call_tool(&queen, MCP_VERSIONS[2], "wait_for_job", json!({"job_id": "job-0"})).await;
    assert!(text.contains("job-0") && failed, "{text}");
}

#[tokio::test]
async fn an_mcp_call_does_not_wait_for_ever_and_its_job_can_be_followed_and_cancelled() {
    let (queen, [hive]) = setup([Answer(&["partial"], Then::Waits)]).await;
    // The clock can not be paused all the time: the server's keep-alive follows the real one.
    let call = async |name, arguments| {
        let later = async {
            // In steps, so that no stream counts as silent
            for _ in 0..10 {
                tokio::time::sleep(Duration::from_millis(50)).await;
                tokio::time::pause();
                tokio::time::advance(Duration::from_secs(5)).await;
                tokio::time::resume();
            }
        };
        tokio::join!(call_tool(&queen, MCP_VERSIONS[1], name, arguments), later).0
    };
    let (text, failed) = call("ask", json!({"model": MODEL, "prompt": "Hi"})).await;
    assert!(text.starts_with("This goes on.") && !failed, "{text}");
    let id = text.split_whitespace().find(|word| word.starts_with("job-")).unwrap();
    assert_eq!(call("wait_for_job", json!({"job_id": id})).await, (text.clone(), false));
    assert!(!hive.cancelled.is_cancelled());
    let end = call_tool(&queen, MCP_VERSIONS[1], "cancel_job", json!({"job_id": id})).await;
    assert_eq!(end, ("Stopped".into(), false));
    hive.until_cancelled().await;
}

#[tokio::test]
async fn an_mcp_client_that_goes_away_stops_its_work() {
    for version in MCP_VERSIONS {
        let (queen, [hive]) = setup([Answer(&["partial"], Then::Waits)]).await;
        let call = call_tool(&queen, version, "ask", json!({"model": MODEL, "prompt": "Hi"}));
        let asked = async {
            while hive.asked() == 0 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::select! {
            answer = call => panic!("{answer:?}"),
            () = asked => {}
        }
        hive.until_cancelled().await;
    }
}
