//! The worker with a loader and an engine that need no model

use anyhow::{bail, ensure, Result};
use llm_worker_rbee::engine::{Engine, Progress, MAX_WAITING};
use llm_worker_rbee::sampling::SamplingConfig;
use llm_worker_rbee::serve;
use rbee_contract::{ErrorCode, Finish, InferReport, Input, JobEvent, WorkerHealth};
use rbee_jobs::{Cancel, ClientError, JobClient, JobCtx};
use serde_json::{json, Value};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio::time::sleep;
use tokio_util::sync::CancellationToken;

const MODEL: &str = "org/repo:file.gguf";

/// Repeats the prompt. "wait" makes it wait for the cancel and then take a while to stop; "break" and "panic" make it
/// fail; "for ever" makes it go on until the cancel. The list has the prompts that reached it.
struct Fake(Arc<Mutex<Vec<String>>>);

impl Engine for Fake {
    fn answer(
        &mut self,
        input: Input,
        config: &SamplingConfig,
        ctx: &JobCtx,
        progress: &Progress,
    ) -> Result<InferReport> {
        let Input::Prompt { prompt } = input else { panic!("not a prompt") };
        self.0.lock().unwrap().push(prompt.clone());
        ctx.token(format!("{prompt} {}", config.max_tokens));
        progress.mark();
        ensure!(prompt != "break", "The model broke");
        assert!(prompt != "panic", "The model panicked");
        while matches!(prompt.as_str(), "wait" | "for ever") && !ctx.cancel.is_cancelled() {
            std::thread::sleep(Duration::from_millis(5));
            if prompt == "for ever" {
                ctx.token(".");
            }
        }
        if prompt == "wait" {
            std::thread::sleep(Duration::from_millis(500));
            self.0.lock().unwrap().push("stopped".into());
        }
        if ctx.cancel.is_cancelled() {
            bail!("Cancelled");
        }
        Ok(InferReport { finish: Finish::Stop, prompt_tokens: 1, completion_tokens: 1 })
    }
}

enum Load {
    Read,
    Ready,
    Fail,
    Panic,
}

struct Worker {
    client: JobClient,
    /// What the loader does next; it waits for each
    load: mpsc::Sender<Load>,
    /// What reached the engine
    seen: Arc<Mutex<Vec<String>>>,
    stopping: CancellationToken,
    ended: JoinHandle<Result<()>>,
}

async fn loading(token: &str) -> Worker {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let engine = Fake(seen.clone());
    let (load, steps) = mpsc::channel();
    let loader = move |progress: &Progress| loop {
        match steps.recv()? {
            Load::Read => progress.mark(),
            Load::Ready => return Ok(engine),
            Load::Fail => bail!("The model is broken"),
            Load::Panic => panic!("The loader panicked"),
        }
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = JobClient {
        http: JobClient::http(),
        base_url: format!("http://{}", listener.local_addr().unwrap()),
        token: (!token.is_empty()).then(|| token.to_string()),
        name: "worker".into(),
        update: "update".into(),
    };
    let stopping = CancellationToken::new();
    let ended = tokio::spawn(serve(listener, MODEL.to_string(), token.into(), loader, stopping.clone()));
    Worker { client, load, seen, stopping, ended }
}

async fn ready(token: &str) -> Worker {
    let worker = loading(token).await;
    worker.load.send(Load::Ready).unwrap();
    while worker.health().await.0 != 200 {
        sleep(Duration::from_millis(10)).await;
    }
    worker
}

impl Worker {
    async fn health(&self) -> (u16, WorkerHealth) {
        let answer = self.client.http.get(format!("{}/health", self.client.base_url)).send().await.unwrap();
        (answer.status().as_u16(), answer.json().await.unwrap())
    }

    async fn idle_ms(&self) -> u64 {
        match self.health().await.1 {
            WorkerHealth::Loading { idle_ms } | WorkerHealth::Ready { idle_ms, .. } => idle_ms,
        }
    }

    /// The events of an answer, and how it ended
    async fn answer(&self, prompt: &str) -> (Vec<JobEvent>, Result<InferReport, ClientError>) {
        let mut events = Vec::new();
        let job = self.client.start(&infer(prompt)).await.unwrap();
        let end = job.finish(|event| events.push(event)).await;
        (events, end)
    }

    async fn refusal(&self, request: &Value) -> (u16, String) {
        refused(self.client.start(request).await.err().expect("accepted"))
    }

    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

fn infer(prompt: &str) -> Value {
    json!({"operation": "infer", "model": MODEL, "prompt": prompt, "max_tokens": 3})
}

fn refused(error: ClientError) -> (u16, String) {
    match error {
        ClientError::Refused { status, message, .. } => (status, message),
        other => panic!("{other:?}"),
    }
}

fn code<T: std::fmt::Debug>(end: Result<T, ClientError>) -> ErrorCode {
    match end {
        Err(ClientError::Failed(error)) => error.code,
        other => panic!("{other:?}"),
    }
}

fn text(text: &str) -> JobEvent {
    JobEvent::Token { text: text.into() }
}

const REPORT: InferReport = InferReport { finish: Finish::Stop, prompt_tokens: 1, completion_tokens: 1 };

#[tokio::test]
async fn health_tells_loading_ready_and_the_time_without_progress() {
    let worker = loading("").await;
    sleep(Duration::from_millis(300)).await;
    let (status, WorkerHealth::Loading { idle_ms }) = worker.health().await else { panic!("not loading") };
    assert_eq!(status, 503);
    assert!(idle_ms >= 300, "{idle_ms}");
    assert_eq!(worker.refusal(&infer("hello")).await, (503, "This worker is still loading its model".into()));

    worker.load.send(Load::Read).unwrap();
    sleep(Duration::from_millis(50)).await;
    assert!(worker.idle_ms().await < 300);

    worker.load.send(Load::Ready).unwrap();
    sleep(Duration::from_millis(50)).await;
    let (status, WorkerHealth::Ready { busy, model, .. }) = worker.health().await else {
        panic!("not ready")
    };
    assert_eq!((status, busy, model.as_str()), (200, false, MODEL));

    // An answer starts the time anew, and it grows while the engine blocks
    sleep(Duration::from_millis(300)).await;
    let mut job = worker.client.start(&infer("wait")).await.unwrap();
    job.next().await.unwrap();
    assert!(worker.idle_ms().await < 300);
    sleep(Duration::from_millis(300)).await;
    assert!(worker.idle_ms().await >= 300);
    assert!(matches!(worker.health().await.1, WorkerHealth::Ready { busy: true, .. }));
    job.cancel().await.unwrap();
    assert!(matches!(worker.health().await.1, WorkerHealth::Ready { busy: false, .. }));
}

#[tokio::test]
async fn a_failed_load_ends_the_worker() {
    for (load, reason) in [(Load::Fail, "The model is broken"), (Load::Panic, "The engine thread crashed")] {
        let worker = loading("").await;
        worker.load.send(load).unwrap();
        assert_eq!(worker.ended.await.unwrap().unwrap_err().to_string(), reason);
    }
}

#[tokio::test]
async fn a_failed_answer_fails_its_job_and_not_the_next() {
    let worker = ready("").await;
    for (prompt, reason) in [("break", "The model broke"), ("panic", "generation panicked: The model panicked")] {
        let (events, end) = worker.answer(prompt).await;
        assert_eq!(events, [text(&format!("{prompt} 3"))]);
        let Err(ClientError::Failed(error)) = end else { panic!("{end:?}") };
        assert_eq!((error.code, error.message.as_str()), (ErrorCode::Internal, reason));
    }
    assert_eq!(worker.answer("hello").await, (vec![text("hello 3")], Ok(REPORT)));
}

#[tokio::test]
async fn a_cancelled_job_leaves_the_engine_free() {
    let worker = ready("").await;
    let mut running = worker.client.start(&infer("wait")).await.unwrap();
    assert_eq!(running.next().await.unwrap(), Some(text("wait 3")));
    let mut waiting = worker.client.start(&infer("never")).await.unwrap();

    // The one that waits ends at once, the one that runs when the engine has let go of it
    assert_eq!(waiting.cancel().await.unwrap(), Cancel::Ended(JobEvent::Cancelled));
    assert_eq!(worker.seen(), ["wait"]);
    assert_eq!(running.cancel().await.unwrap(), Cancel::Ended(JobEvent::Cancelled));
    assert_eq!(worker.seen(), ["wait", "stopped"]);

    assert_eq!(worker.answer("hello").await, (vec![text("hello 3")], Ok(REPORT)));
    assert_eq!(worker.seen(), ["wait", "stopped", "hello"]);
}

#[tokio::test]
async fn only_so_many_requests_wait() {
    let worker = ready("").await;
    let mut running = worker.client.start(&infer("wait")).await.unwrap();
    running.next().await.unwrap();
    let mut waiting = Vec::new();
    for _ in 0..MAX_WAITING {
        waiting.push(worker.client.start(&infer("hello")).await.unwrap());
    }
    let (status, message) = worker.refusal(&infer("too many")).await;
    assert_eq!(status, 503);
    assert!(message.contains("worker is busy"), "{message}");

    // A cancel frees its place while the other answer still runs
    waiting.pop().unwrap().cancel().await.unwrap();
    waiting.push(worker.client.start(&infer("hello")).await.unwrap());
    assert_eq!(worker.seen(), ["wait"]);

    running.cancel().await.unwrap();
    for job in waiting {
        assert_eq!(job.finish(|_| {}).await, Ok(REPORT));
    }
    assert!(!worker.seen().contains(&"too many".to_string()));
}

#[tokio::test]
async fn a_worker_answers_only_for_its_model() {
    let worker = ready("").await;
    for model in ["org/other:file.gguf", "org/repo:other.gguf", "org/other"] {
        let (status, message) = worker.refusal(&json!({"operation": "infer", "model": model, "prompt": "p"})).await;
        assert_eq!(status, 400);
        assert!(message.contains(MODEL) && message.contains(model), "{message}");
    }
    assert!(worker.seen().is_empty());
    for model in [MODEL, "org/repo", "hf:org/repo:file.gguf"] {
        let request = json!({"operation": "infer", "model": model, "prompt": "p"});
        let job = worker.client.start(&request).await.unwrap();
        assert_eq!(job.finish(|_| {}).await, Ok(REPORT));
    }
}

#[tokio::test]
async fn a_value_out_of_range_is_refused_before_it_waits() {
    let worker = ready("").await;
    for (name, value) in
        [("temperature", json!(2.5)), ("top_p", json!(0)), ("repetition_penalty", json!(0)), ("max_tokens", json!(0))]
    {
        let mut request = infer("hello");
        request[name] = value;
        let (status, message) = worker.refusal(&request).await;
        assert_eq!(status, 400);
        assert!(message.starts_with(&format!("{name} must be ")), "{message}");
    }
    let empty = json!({"operation": "infer", "model": MODEL, "messages": []});
    assert_eq!(worker.refusal(&empty).await, (400, "messages must not be empty".into()));
    assert!(worker.seen().is_empty());
}

#[tokio::test]
async fn a_wrong_request_or_token_is_refused_with_its_reason() {
    let worker = ready("secret").await;
    assert_eq!(worker.answer("hello").await.1, Ok(REPORT));

    let (status, message) = worker.refusal(&json!({"operation": "infer"})).await;
    assert_eq!(status, 400);
    assert!(message.contains("model"), "{message}");

    let client = &worker.client;
    for (token, reason) in
        [(None, "requires RBEE_WORKER_TOKEN"), (Some("wrong".to_string()), "not this worker's RBEE_WORKER_TOKEN")]
    {
        let stranger = JobClient { token, ..client.clone() };
        let (status, message) = refused(stranger.start(&infer("hello")).await.err().unwrap());
        assert_eq!(status, 401);
        assert!(message.contains(reason), "{message}");
    }
    let other_scheme = client.http.post(format!("{}/v1/jobs", client.base_url)).basic_auth("secret", Some("secret"));
    assert_eq!(other_scheme.json(&infer("hello")).send().await.unwrap().status(), 401);
}

#[tokio::test]
async fn a_stop_ends_what_waits_at_once_and_what_runs_after_a_while() {
    let worker = ready("").await;
    let mut running = worker.client.start(&infer("for ever")).await.unwrap();
    running.next().await.unwrap();
    let waiting = worker.client.start(&infer("never")).await.unwrap();

    let stop = tokio::time::Instant::now();
    worker.stopping.cancel();
    assert_eq!(code(waiting.finish::<Value>(|_| {}).await), ErrorCode::Unavailable);
    assert_eq!(worker.refusal(&infer("late")).await, (503, "This worker is stopping".into()));
    assert!(stop.elapsed() < Duration::from_secs(10));

    // From here on a wait takes no real time
    tokio::time::pause();
    assert_eq!(code(running.finish::<Value>(|_| {}).await), ErrorCode::Unavailable);
    assert!(stop.elapsed() >= Duration::from_secs(10));
    assert_eq!(worker.seen(), ["for ever"]);
    worker.ended.await.unwrap().unwrap();
}
