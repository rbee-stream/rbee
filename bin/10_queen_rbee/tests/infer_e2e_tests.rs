//! End-to-end operations through the queen: client → queen job API → hive.
//!
//! The hive is a small HTTP server with the job API of the real one.

use axum::{response::sse::Event, routing::get, Router};
use futures::{stream, StreamExt};
use queen_rbee::{app, Machines, QueenState};
use rbee_contract::{
    Backend, ChatMessage, ErrorCode, HiveOperation, HiveSnapshot, InferRequest, Input, JobError, JobEvent, MachineSource,
    MachineState, QueenRequest, QueenSnapshot, Sampling, WorkerInfo, WorkerKind, WorkerState,
};
use rbee_daemon::{Machine, Settings};
use rbee_jobs::{protocol_layer, routes, Cancel, ClientError, JobClient, JobCtx, Jobs, Policy};
use serde_json::{json, Value};
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

const MODEL: &str = "test-model";
const WORKER: &str = "cpu0-1a2b";

/// What the fake worker does with a request
#[derive(Clone, Copy)]
enum Answer {
    Tokens(&'static [&'static str]),
    /// These tokens, then an error
    Fails(&'static [&'static str]),
    /// One token, then nothing until it is cancelled
    Waits,
}

const HELLO_WORLD: Answer = Answer::Tokens(&["Hello", ",", " world"]);

#[derive(Clone)]
struct FakeWorker {
    /// Requests received
    requests: Arc<Mutex<Vec<InferRequest>>>,
    /// Fires when a request was cancelled
    cancelled: CancellationToken,
    answer: Answer,
}

impl FakeWorker {
    async fn run(self, ctx: JobCtx) -> anyhow::Result<()> {
        let tokens = match self.answer {
            Answer::Tokens(tokens) | Answer::Fails(tokens) => tokens,
            Answer::Waits => &["partial"],
        };
        tokens.iter().for_each(|token| ctx.token(*token));
        match self.answer {
            Answer::Tokens(_) => Ok(()),
            Answer::Fails(_) => anyhow::bail!("out of memory"),
            Answer::Waits => {
                ctx.cancel.cancelled().await;
                self.cancelled.cancel();
                anyhow::bail!("cancelled")
            }
        }
    }

    fn router(&self) -> Router {
        let (worker, jobs) = (self.clone(), Jobs::default());
        let starter = jobs.clone();
        routes(jobs, move |operation: HiveOperation| {
            let HiveOperation::Infer { worker_id, request } = operation else { panic!("{operation:?}") };
            assert_eq!(worker_id, WORKER);
            worker.requests.lock().unwrap().push(request);
            let worker = worker.clone();
            starter.start(Policy::WhileWatched, |ctx| worker.run(ctx))
        })
    }
}

async fn serve(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{addr}")
}

/// Serve a hive with these job routes, one ready worker and one that loads.
async fn serve_hive(jobs: Router) -> String {
    let worker = WorkerInfo {
        id: WORKER.into(),
        kind: WorkerKind::Llm,
        backend: Backend::Cpu,
        device: 0,
        model: MODEL.into(),
        state: WorkerState::Ready,
        active: 0,
        job_id: None,
        reason: None,
    };
    let loading = WorkerInfo { id: "cpu0-ffff".into(), model: "other".into(), state: WorkerState::Starting, ..worker.clone() };
    let snapshot = serde_json::to_string(&HiveSnapshot { devices: vec![], workers: vec![worker, loading] }).unwrap();
    let state = move || {
        let first = stream::iter([Ok::<_, Infallible>(Event::default().data(snapshot.clone()))]);
        async move { rbee_jobs::sse(first.chain(stream::pending())) }
    };
    serve(jobs.route("/v1/state/stream", get(state)).layer(protocol_layer("test"))).await
}

/// A queen with the hive "localhost" at `hive_url`, once it is connected
async fn queen(hive_url: &str) -> JobClient {
    queen_with(Jobs::default(), hive_url).await
}

async fn queen_with(jobs: Jobs, hive_url: &str) -> JobClient {
    let queen = queen_of(jobs, "localhost", hive_url).await;
    let (_, states) = queen.events("/v1/state/stream").await.unwrap();
    let online = states.any(|state| async move {
        let QueenSnapshot { machines } = serde_json::from_str(&state.unwrap().data).unwrap();
        matches!(machines[0].state, MachineState::Online { .. })
    });
    assert!(timeout(Duration::from_secs(10), online).await.expect("the hive is not connected"));
    queen
}

/// A queen with one machine on its list
async fn queen_of(jobs: Jobs, name: &str, hive_url: &str) -> JobClient {
    let url = Some(hive_url.to_string());
    let machine = Machine { name: name.into(), url, ssh: None, token: None, source: MachineSource::File };
    let machines = Machines::follow(move || Ok(vec![machine.clone()])).unwrap();
    let settings = Settings {
        port: 0,
        bind: "127.0.0.1".parse().unwrap(),
        token: None,
        allowed_origins: vec![],
        trusted_hosts: vec![],
    };
    let queen = app(&settings, QueenState::new(machines, CancellationToken::new()), jobs);
    JobClient {
        http: JobClient::http(),
        base_url: serve(queen).await,
        token: None,
        name: "queen".into(),
        update: "rbee queen install".into(),
        version: "test",
    }
}

/// Start a hive with a fake worker, and a queen that knows it
async fn setup(answer: Answer) -> (JobClient, FakeWorker) {
    let worker = FakeWorker { requests: Default::default(), cancelled: CancellationToken::new(), answer };
    let hive_url = serve_hive(worker.router()).await;
    (queen(&hive_url).await, worker)
}

fn infer_request(model: &str, prompt: &str) -> InferRequest {
    InferRequest {
        model: model.into(),
        input: Input::Prompt { prompt: prompt.into() },
        sampling: Sampling { max_tokens: Some(16), temperature: Some(0.0), ..Default::default() },
    }
}

fn infer(model: &str, prompt: &str) -> QueenRequest {
    QueenRequest::Infer { request: infer_request(model, prompt), hive_id: None, worker_id: None }
}

/// Run an operation through the queen; returns (token text, result)
async fn run(queen: &JobClient, request: QueenRequest) -> (String, Result<Value, ClientError>) {
    let mut tokens = String::new();
    let result = async {
        queen.start(&request).await?.finish(|event| {
            if let JobEvent::Token { text } = event {
                tokens.push_str(&text);
            }
        }).await
    };
    let result = timeout(Duration::from_secs(10), result).await.expect("job did not finish");
    (tokens, result)
}

fn failure(result: Result<Value, ClientError>) -> JobError {
    match result {
        Err(ClientError::Failed(error)) => error,
        other => panic!("not failed: {other:?}"),
    }
}

#[tokio::test]
async fn tokens_stream_from_worker_to_client() {
    let (queen, worker) = setup(HELLO_WORLD).await;

    let (tokens, result) = run(&queen, infer(MODEL, "Say hello")).await;

    result.unwrap();
    assert_eq!(tokens, "Hello, world");
    assert_eq!(*worker.requests.lock().unwrap(), vec![infer_request(MODEL, "Say hello")]);
}

#[tokio::test]
async fn worker_error_fails_the_job() {
    let (queen, _worker) = setup(Answer::Fails(&["partial"])).await;

    let (tokens, result) = run(&queen, infer(MODEL, "hi")).await;

    assert_eq!(tokens, "partial");
    assert_eq!(failure(result), JobError::new(ErrorCode::Internal, "out of memory"));
}

#[tokio::test]
async fn unknown_model_is_not_found() {
    let (queen, worker) = setup(HELLO_WORLD).await;

    let (_tokens, result) = run(&queen, infer("no-such-model", "hi")).await;

    assert_eq!(failure(result).code, ErrorCode::NotFound);
    assert!(worker.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn cancelling_an_inference_stops_the_worker() {
    let (queen, worker) = setup(Answer::Waits).await;
    let mut job = queen.start(&infer(MODEL, "hi")).await.unwrap();
    assert_eq!(job.next().await.unwrap(), Some(JobEvent::Token { text: "partial".into() }));

    assert_eq!(job.cancel().await.unwrap(), Cancel::Ended(JobEvent::Cancelled));
    assert!(worker.cancelled.is_cancelled());
}

#[tokio::test]
async fn a_hive_operation_gives_what_the_hive_gave() {
    let (jobs, asked) = (Jobs::default(), Arc::new(Mutex::new(Vec::new())));
    let (starter, seen) = (jobs.clone(), asked.clone());
    let hive = routes(jobs, move |operation: HiveOperation| {
        seen.lock().unwrap().push(operation.clone());
        starter.start(Policy::ToEnd, |ctx| async move {
            ctx.percent("Downloading", 50.0);
            match operation {
                HiveOperation::ModelDelete { .. } => Err(JobError::new(ErrorCode::NotFound, "no such model").into()),
                _ => anyhow::Ok(json!({"models": []})),
            }
        })
    });
    let hive_url = serve_hive(hive).await;
    let queen = queen(&hive_url).await;
    let on = |hive_id: &str, operation| QueenRequest::Hive { hive_id: hive_id.into(), operation };

    let mut events = Vec::new();
    let job = queen.start(&on("localhost", HiveOperation::ModelList)).await.unwrap();
    let models: Value = job.finish(|event| events.push(event)).await.unwrap();
    assert_eq!(models, json!({"models": []}));
    assert_eq!(events, [JobEvent::Progress { message: "Downloading".into(), percent: Some(50.0) }]);

    let delete = HiveOperation::ModelDelete { id: "org/repo:a.gguf".into() };
    let (_, result) = run(&queen, on("localhost", delete.clone())).await;
    assert_eq!(failure(result), JobError::new(ErrorCode::NotFound, "no such model"));
    assert_eq!(*asked.lock().unwrap(), [HiveOperation::ModelList, delete]);

    let (_, result) = run(&queen, on("elsewhere", HiveOperation::ModelList)).await;
    assert_eq!(failure(result).code, ErrorCode::NotFound);
}

#[tokio::test]
async fn an_operation_for_a_hive_of_an_older_version_tells_how_to_update_it() {
    let old = || async { [("x-rbee-protocol", "0"), ("x-rbee-version", "0.0.9")] };
    let hive_url = serve(Router::new().fallback(old)).await;
    let queen = queen_of(Jobs::default(), "pc", &hive_url).await;

    let list = QueenRequest::Hive { hive_id: "pc".into(), operation: HiveOperation::ModelList };
    let error = failure(run(&queen, list).await.1);

    assert_eq!(error.code, ErrorCode::Unavailable);
    assert!(error.message.contains("hive 'pc' is version 0.0.9"), "{}", error.message);
    assert!(error.message.contains("rbee hive install pc"), "{}", error.message);
}

#[tokio::test]
async fn a_stop_of_the_queen_cancels_an_inference_but_not_the_work_of_a_hive() {
    let (hive_jobs, hive_cancelled, infer_cancelled) = (Jobs::default(), CancellationToken::new(), CancellationToken::new());
    let (starter, downloads, inferences) = (hive_jobs.clone(), hive_cancelled.clone(), infer_cancelled.clone());
    let hive = routes(hive_jobs, move |operation: HiveOperation| {
        let infers = matches!(operation, HiveOperation::Infer { .. });
        let cancelled = if infers { inferences.clone() } else { downloads.clone() };
        starter.start(Policy::ToEnd, |ctx| async move {
            ctx.progress("At work");
            ctx.cancel.cancelled().await;
            cancelled.cancel();
            Err::<(), _>(anyhow::anyhow!("cancelled"))
        })
    });
    let hive_url = serve_hive(hive).await;
    let jobs = Jobs::default();
    let queen = queen_with(jobs.clone(), &hive_url).await;

    let download = QueenRequest::Hive {
        hive_id: "localhost".into(),
        operation: HiveOperation::ModelDownload { model: "org/repo:a.gguf".into() },
    };
    let mut download = queen.start(&download).await.unwrap();
    let mut inference = queen.start(&infer(MODEL, "hi")).await.unwrap();
    download.next().await.unwrap().unwrap();
    inference.next().await.unwrap().unwrap();
    jobs.shutdown().await;

    let error = failure(download.finish(|_| {}).await);
    assert_eq!(error.code, ErrorCode::Unavailable);
    assert!(error.message.contains("goes on at hive 'localhost'"), "{}", error.message);
    assert_eq!(failure(inference.finish(|_| {}).await).code, ErrorCode::Unavailable);
    assert!(infer_cancelled.is_cancelled());
    timeout(Duration::from_millis(500), hive_cancelled.cancelled()).await.expect_err("the hive was told to cancel");
}

fn chat_body(stream: bool) -> Value {
    json!({
        "model": MODEL,
        "stream": stream,
        "messages": [{"role": "user", "content": "Say hello"}],
    })
}

async fn chat(queen: &JobClient, body: Value) -> reqwest::Response {
    queen.http.post(format!("{}/v1/chat/completions", queen.base_url)).json(&body).send().await.unwrap()
}

#[tokio::test]
async fn openai_lists_models() {
    let (queen, _worker) = setup(HELLO_WORLD).await;

    let body: Value = reqwest::get(format!("{}/v1/models", queen.base_url)).await.unwrap().json().await.unwrap();

    // Not that of the worker that still loads
    assert_eq!((body["data"].as_array().unwrap().len(), &body["data"][0]["id"]), (1, &json!(MODEL)));
}

#[tokio::test]
async fn openai_chat_completion() {
    let (queen, worker) = setup(HELLO_WORLD).await;

    let body: Value = chat(&queen, chat_body(false)).await.json().await.unwrap();

    assert_eq!(body["object"], "chat.completion");
    assert_eq!(body["choices"][0]["message"]["content"], "Hello, world");
    let expected = InferRequest {
        model: MODEL.into(),
        input: Input::Messages { messages: vec![ChatMessage { role: "user".into(), content: "Say hello".into() }] },
        sampling: Sampling::default(),
    };
    assert_eq!(*worker.requests.lock().unwrap(), vec![expected]);
}

/// The `data:` lines of an OpenAI stream without the last, which must be `[DONE]`
fn chunks(text: &str) -> Vec<Value> {
    let mut data: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("data: ")).collect();
    assert_eq!(data.pop(), Some("[DONE]"));
    data.iter().map(|d| serde_json::from_str(d).unwrap()).collect()
}

#[tokio::test]
async fn openai_chat_completion_streams_chunks() {
    let (queen, _worker) = setup(HELLO_WORLD).await;

    let chunks = chunks(&chat(&queen, chat_body(true)).await.text().await.unwrap());

    let content: String =
        chunks.iter().filter_map(|c| c["choices"][0]["delta"]["content"].as_str()).collect();
    assert_eq!(content, "Hello, world");
    assert_eq!(chunks.last().unwrap()["choices"][0]["finish_reason"], "stop");
}

#[tokio::test]
async fn openai_tells_a_failure_of_the_worker() {
    let (queen, _worker) = setup(Answer::Fails(&["partial"])).await;

    let chunks = chunks(&chat(&queen, chat_body(true)).await.text().await.unwrap());
    assert_eq!(chunks.last().unwrap()["error"]["message"], "out of memory");

    let answer = chat(&queen, chat_body(false)).await;
    assert_eq!(answer.status(), 502);
    let body: Value = answer.json().await.unwrap();
    assert_eq!(body["error"]["message"], "out of memory");
}

#[tokio::test]
async fn an_openai_client_that_goes_away_stops_the_worker() {
    for stream in [true, false] {
        let (queen, worker) = setup(Answer::Waits).await;
        // Ends without the rest of the answer, which never comes
        let _ = timeout(Duration::from_millis(500), async { chat(&queen, chat_body(stream)).await.text().await }).await;
        timeout(Duration::from_secs(5), worker.cancelled.cancelled()).await.expect("the worker goes on");
        assert_eq!(worker.requests.lock().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn openai_unknown_model_is_404() {
    let (queen, _worker) = setup(HELLO_WORLD).await;

    let body = json!({"model": "nope", "messages": [{"role": "user", "content": "hi"}]});

    assert_eq!(chat(&queen, body).await.status(), 404);
}

#[tokio::test]
async fn removed_operation_is_refused() {
    let (queen, _worker) = setup(HELLO_WORLD).await;

    let error = queen.start(&json!({"operation": "rhai_script_list"})).await.err().unwrap();

    assert!(matches!(error, ClientError::Refused { status: 400, .. }), "{error:?}");
}

#[tokio::test]
async fn a_stop_ends_the_streams_that_are_not_of_a_job() {
    let (queen, worker) = setup(Answer::Waits).await;
    let body = json!({"model": MODEL, "messages": [{"role": "user", "content": "hi"}], "stream": true});
    let chat = chat(&queen, body).await;
    let state = reqwest::get(format!("{}/v1/state/stream", queen.base_url)).await.unwrap();

    let shutdown = format!("{}/v1/shutdown", queen.base_url);
    queen.http.post(shutdown).send().await.unwrap().error_for_status().unwrap();

    let ends = async { (chat.text().await.unwrap(), state.text().await.unwrap()) };
    let (chat, state) = timeout(Duration::from_secs(5), ends).await.expect("a stream is still open");
    assert!(chat.contains(r#""error":{"message":"The queen is stopping""#), "{chat}");
    timeout(Duration::from_secs(5), worker.cancelled.cancelled()).await.expect("the worker still answers");
    let state = state.lines().find_map(|line| line.strip_prefix("data: ")).unwrap();
    let QueenSnapshot { machines } = serde_json::from_str(state).unwrap();
    let MachineState::Online { version, snapshot } = &machines[0].state else { panic!("{machines:?}") };
    assert_eq!((machines[0].name.as_str(), version.as_str(), snapshot.workers.len()), ("localhost", "test", 2));
}
