//! End-to-end inference through the queen: client → queen job API → scheduler → worker.
//!
//! The worker is a small fake HTTP server that speaks the real worker protocol
//! (`POST /v1/jobs` with a `WorkerRequest`, then an SSE stream of token events).

use axum::{
    extract::{Path, State},
    response::sse::{Event, Sse},
    routing::{get, post},
    Json, Router,
};
use futures::stream::{self, Stream};
use job_server::JobRegistry;
use queen_rbee::http::{
    handle_chat_completions, handle_create_job, handle_list_models, handle_stream_job, SchedulerState,
};
use queen_rbee_telemetry_registry::TelemetryRegistry;
use rbee_contract::{
    ChatMessage, HealthStatus, HiveInfo, InferRequest, Input, OperationalStatus, ProcessStats, QueenRequest, Sampling,
    WorkerRequest,
};
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

const MODEL: &str = "test-model";

#[derive(Clone)]
struct FakeWorker {
    /// Requests received
    requests: Arc<Mutex<Vec<InferRequest>>>,
    /// SSE `data:` payloads the stream sends, in order
    events: Vec<String>,
}

async fn worker_create_job(
    State(worker): State<FakeWorker>,
    Json(payload): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let WorkerRequest::Infer(request) = serde_json::from_value(payload)
        .map_err(|e| (axum::http::StatusCode::BAD_REQUEST, e.to_string()))?;
    worker.requests.lock().unwrap().push(request);
    Ok(Json(serde_json::json!({"job_id": "w-1", "sse_url": "/v1/jobs/w-1/stream"})))
}

async fn worker_stream(
    Path(_job_id): Path<String>,
    State(worker): State<FakeWorker>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    Sse::new(stream::iter(worker.events.into_iter().map(|e| Ok(Event::default().data(e)))))
}

async fn serve(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{addr}")
}

/// Start a fake worker and a queen whose registry knows about it
async fn setup(events: Vec<&str>) -> (String, FakeWorker) {
    let worker = FakeWorker {
        requests: Arc::new(Mutex::new(Vec::new())),
        events: events.into_iter().map(String::from).collect(),
    };
    let worker_url = serve(
        Router::new()
            .route("/v1/jobs", post(worker_create_job))
            .route("/v1/jobs/{job_id}/stream", get(worker_stream))
            .with_state(worker.clone()),
    )
    .await;
    let worker_port = worker_url.rsplit(':').next().unwrap().to_string();

    let telemetry = Arc::new(TelemetryRegistry::new());
    telemetry.register_hive(HiveInfo {
        id: "localhost".into(),
        hostname: "http://127.0.0.1:7835".into(),
        port: 7835,
        operational_status: OperationalStatus::Ready,
        health_status: HealthStatus::Healthy,
        version: "test".into(),
    });
    telemetry.update_workers(
        "localhost",
        vec![ProcessStats {
            pid: 1,
            group: "llm".into(),
            instance: worker_port,
            cpu_pct: 0.0,
            rss_mb: 0,
            io_r_mb_s: 0.0,
            io_w_mb_s: 0.0,
            uptime_s: 0,
            gpu_util_pct: 0.0,
            vram_mb: 0,
            total_vram_mb: 0,
            model: Some(MODEL.into()),
        }],
    );

    let state = SchedulerState { registry: Arc::new(JobRegistry::new()), hive_registry: telemetry };
    let queen_url = serve(
        Router::new()
            .route("/v1/jobs", post(handle_create_job))
            .route("/v1/jobs/{job_id}/stream", get(handle_stream_job))
            .route("/v1/models", get(handle_list_models))
            .route("/v1/chat/completions", post(handle_chat_completions))
            .with_state(state),
    )
    .await;

    (queen_url, worker)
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

/// Run an operation through the queen; returns (token text, raw lines, result)
async fn run(queen_url: &str, request: QueenRequest) -> (String, Vec<String>, anyhow::Result<()>) {
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = lines.clone();
    let client = job_client::JobClient::new(queen_url);
    let (_job_id, stream) = client
        .submit_and_stream(&request, move |line| {
            sink.lock().unwrap().push(line.to_string());
            Ok(())
        })
        .await
        .unwrap();
    let result = tokio::time::timeout(std::time::Duration::from_secs(10), stream)
        .await
        .expect("stream did not finish");

    let lines = lines.lock().unwrap().clone();
    let tokens = lines
        .iter()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|e| e["type"] == "token")
        .map(|e| e["text"].as_str().unwrap().to_string())
        .collect();
    (tokens, lines, result)
}

#[tokio::test]
async fn tokens_stream_from_worker_to_client() {
    let (queen_url, worker) = setup(vec![
        r#"{"type":"started","job_id":"w-1","model":"m","started_at":"0"}"#,
        r#"{"type":"token","t":"Hello","i":0}"#,
        r#"{"type":"token","t":",","i":1}"#,
        r#"{"type":"token","t":" world","i":2}"#,
        "[DONE]",
    ])
    .await;

    let (tokens, lines, result) = run(&queen_url, infer(MODEL, "Say hello")).await;

    result.unwrap();
    assert_eq!(tokens, "Hello, world");
    assert_eq!(lines.last().map(String::as_str), Some("[DONE]"));
    assert_eq!(*worker.requests.lock().unwrap(), vec![infer_request(MODEL, "Say hello")]);
}

#[tokio::test]
async fn worker_error_fails_the_job() {
    let (queen_url, _worker) = setup(vec![
        r#"{"type":"token","t":"partial","i":0}"#,
        r#"{"type":"error","code":"GENERATION_ERROR","message":"out of memory"}"#,
        "[DONE]",
    ])
    .await;

    let (tokens, _lines, result) = run(&queen_url, infer(MODEL, "hi")).await;

    assert_eq!(tokens, "partial");
    let err = result.unwrap_err().to_string();
    assert!(err.contains("out of memory"), "unexpected error: {err}");
}

#[tokio::test]
async fn unknown_model_fails_with_error_marker() {
    let (queen_url, worker) = setup(vec!["[DONE]"]).await;

    let (_tokens, lines, result) = run(&queen_url, infer("no-such-model", "hi")).await;

    assert!(result.is_err());
    assert!(lines.last().unwrap().starts_with("[ERROR]"), "lines: {lines:?}");
    assert!(worker.requests.lock().unwrap().is_empty());
}

const HELLO_WORLD: [&str; 4] = [
    r#"{"type":"token","t":"Hello","i":0}"#,
    r#"{"type":"token","t":",","i":1}"#,
    r#"{"type":"token","t":" world","i":2}"#,
    "[DONE]",
];

fn chat_body(stream: bool) -> serde_json::Value {
    serde_json::json!({
        "model": MODEL,
        "stream": stream,
        "messages": [{"role": "user", "content": "Say hello"}],
    })
}

#[tokio::test]
async fn openai_lists_models() {
    let (queen_url, _worker) = setup(vec!["[DONE]"]).await;

    let body: serde_json::Value =
        reqwest::get(format!("{queen_url}/v1/models")).await.unwrap().json().await.unwrap();

    assert_eq!(body["data"][0]["id"], MODEL);
}

#[tokio::test]
async fn openai_chat_completion() {
    let (queen_url, worker) = setup(HELLO_WORLD.to_vec()).await;

    let body: serde_json::Value = reqwest::Client::new()
        .post(format!("{queen_url}/v1/chat/completions"))
        .json(&chat_body(false))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    assert_eq!(body["object"], "chat.completion");
    assert_eq!(body["choices"][0]["message"]["content"], "Hello, world");
    // A worker of 0.1.1 requires these two numbers, so the queen adds them.
    let expected = InferRequest {
        model: MODEL.into(),
        input: Input::Messages { messages: vec![ChatMessage { role: "user".into(), content: "Say hello".into() }] },
        sampling: Sampling { max_tokens: Some(512), temperature: Some(1.0), ..Default::default() },
    };
    assert_eq!(*worker.requests.lock().unwrap(), vec![expected]);
}

#[tokio::test]
async fn openai_chat_completion_streams_chunks() {
    let (queen_url, _worker) = setup(HELLO_WORLD.to_vec()).await;

    let text = reqwest::Client::new()
        .post(format!("{queen_url}/v1/chat/completions"))
        .json(&chat_body(true))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();

    let data: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("data: ")).collect();
    assert_eq!(data.last(), Some(&"[DONE]"));
    let chunks: Vec<serde_json::Value> =
        data[..data.len() - 1].iter().map(|d| serde_json::from_str(d).unwrap()).collect();
    let content: String =
        chunks.iter().filter_map(|c| c["choices"][0]["delta"]["content"].as_str()).collect();
    assert_eq!(content, "Hello, world");
    assert_eq!(chunks.last().unwrap()["choices"][0]["finish_reason"], "stop");
}

#[tokio::test]
async fn openai_unknown_model_is_404() {
    let (queen_url, _worker) = setup(vec!["[DONE]"]).await;

    let response = reqwest::Client::new()
        .post(format!("{queen_url}/v1/chat/completions"))
        .json(&serde_json::json!({"model": "nope", "messages": [{"role": "user", "content": "hi"}]}))
        .send()
        .await
        .unwrap();

    assert_eq!(response.status(), 404);
}

#[tokio::test]
async fn removed_operation_fails() {
    let (queen_url, _worker) = setup(vec![]).await;
    let client = reqwest::Client::new();

    let job: serde_json::Value = client
        .post(format!("{queen_url}/v1/jobs"))
        .json(&serde_json::json!({"operation": "rhai_script_list"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let stream_url = format!("{queen_url}{}", job["sse_url"].as_str().unwrap());
    let body = client.get(stream_url).send().await.unwrap().text().await.unwrap();

    assert!(body.contains("[ERROR] Failed to parse operation"), "unexpected stream: {body}");
    assert!(!body.contains("[DONE]"), "unexpected stream: {body}");
}
