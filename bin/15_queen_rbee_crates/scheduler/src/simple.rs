//! Simple scheduler: least-busy worker that serves the requested model

use crate::types::{JobRequest, ScheduleResult, SchedulerError};
use crate::JobScheduler;
use futures::StreamExt;
use observability_narration_core::{n, with_narration_context, NarrationContext};
use queen_rbee_telemetry_registry::TelemetryRegistry;
use rbee_contract::{InferRequest, JobAccepted, NoSingleModel, WorkerRequest};
use serde_json::{json, Value};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

/// How long a worker may stay silent mid-generation before the request is abandoned
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(120);

/// Picks the worker for a model with the fewest requests in flight (see
/// [`TelemetryRegistry::find_best_worker_for_model`]) and streams its tokens.
pub struct SimpleScheduler {
    worker_registry: Arc<TelemetryRegistry>,
    idle_timeout: Duration,
}

impl SimpleScheduler {
    /// Create a new simple scheduler
    pub fn new(worker_registry: Arc<TelemetryRegistry>) -> Self {
        Self { worker_registry, idle_timeout: DEFAULT_IDLE_TIMEOUT }
    }

    /// Change how long a worker may send nothing before the request fails
    pub fn with_idle_timeout(mut self, idle_timeout: Duration) -> Self {
        self.idle_timeout = idle_timeout;
        self
    }

    /// Run the request on the scheduled worker, calling `on_token` for each token.
    ///
    /// `on_token` is awaited before the next chunk is read, so a slow consumer slows the
    /// worker stream down instead of dropping tokens. If it returns an error (for example
    /// because the client went away) the worker connection is dropped.
    pub async fn execute_job<F, Fut>(
        &self,
        result: ScheduleResult,
        request: JobRequest,
        mut on_token: F,
    ) -> Result<(), SchedulerError>
    where
        F: FnMut(String) -> Fut,
        Fut: Future<Output = Result<(), SchedulerError>>,
    {
        let ctx = NarrationContext::new().with_job_id(&request.job_id);
        with_narration_context(ctx, async move {
            let _in_flight = self.worker_registry.begin_request(&result.hive_id, &result.worker_port.to_string());
            let worker_url = &result.worker_url;
            let client = reqwest::Client::new();

            n!("infer_post_start", "📤 Sending inference request to worker at {}", worker_url);

            // Workers spawned by a hive with RBEE_TOKEN require it
            let token = env_config::shared_token();
            let with_token = |request: reqwest::RequestBuilder| match &token {
                Some(t) => request.bearer_auth(t),
                None => request,
            };

            let body = worker_body(request.infer, &result.hive_id);
            let response = with_token(client.post(format!("{}/v1/jobs", worker_url))).json(&body).send().await?;
            if !response.status().is_success() {
                let status = response.status().as_u16();
                let message = response.text().await.unwrap_or_default();
                return Err(SchedulerError::WorkerError { status, message });
            }
            let worker_job: JobAccepted =
                response.json().await.map_err(|e| SchedulerError::ParseError(e.to_string()))?;

            let stream_url = format!("{}{}", worker_url, worker_job.sse_url);
            let stream_response = with_token(client.get(&stream_url))
                .send()
                .await
                .map_err(|e| SchedulerError::StreamConnectionFailed(e.to_string()))?;
            if !stream_response.status().is_success() {
                let status = stream_response.status().as_u16();
                let message = stream_response.text().await.unwrap_or_default();
                return Err(SchedulerError::WorkerError { status, message });
            }

            let mut stream = stream_response.bytes_stream();
            let mut buffer = Vec::new();

            loop {
                let chunk = match tokio::time::timeout(self.idle_timeout, stream.next()).await {
                    Err(_) => return Err(SchedulerError::IdleTimeout(self.idle_timeout)),
                    Ok(None) => {
                        return Err(SchedulerError::StreamReadError(
                            "worker closed the stream before [DONE]".into(),
                        ))
                    }
                    Ok(Some(chunk)) => chunk.map_err(|e| SchedulerError::StreamReadError(e.to_string()))?,
                };
                buffer.extend_from_slice(&chunk);

                while let Some(pos) = buffer.iter().position(|&b| b == b'\n') {
                    let line: Vec<u8> = buffer.drain(..=pos).collect();
                    match parse_worker_line(&String::from_utf8_lossy(&line)) {
                        WorkerLine::Token(text) => on_token(text).await?,
                        WorkerLine::Error(message) => return Err(SchedulerError::GenerationFailed(message)),
                        WorkerLine::Done => {
                            n!("infer_complete", "✅ Inference complete");
                            return Ok(());
                        }
                        WorkerLine::Other => {}
                    }
                }
            }
        })
        .await
    }

    /// Base URL of a worker, using the host its hive was registered with
    fn worker_url(&self, hive_id: &str, port: u16) -> String {
        let host = self
            .worker_registry
            .get_hive(hive_id)
            .and_then(|hive| host_of(&hive.hostname))
            .unwrap_or_else(|| "localhost".to_string());
        format!("http://{}:{}", host, port)
    }
}

/// Host part of a hive address, which may be a full URL ("http://10.0.0.5:7835") or a bare host
fn host_of(address: &str) -> Option<String> {
    if let Ok(url) = url::Url::parse(address) {
        if let Some(host) = url.host_str() {
            return Some(host.to_string());
        }
    }
    let host = address.split(':').next().unwrap_or("").trim();
    (!host.is_empty()).then(|| host.to_string())
}

/// The request as a worker takes it. A worker of 0.1.1 refuses it without these four fields. A newer one ignores
/// `hive_id`, takes messages over a prompt, and would choose the same two numbers itself.
fn worker_body(request: InferRequest, hive_id: &str) -> Value {
    let mut body = json!(WorkerRequest::Infer(request));
    for (field, value) in
        [("hive_id", json!(hive_id)), ("prompt", json!("")), ("max_tokens", json!(512)), ("temperature", json!(1.0))]
    {
        if body[field].is_null() {
            body[field] = value;
        }
    }
    body
}

#[derive(Debug, PartialEq)]
enum WorkerLine {
    Token(String),
    Error(String),
    Done,
    Other,
}

/// Interpret one line of a worker's SSE stream.
///
/// Workers send `data: {"type":"token","t":"…","i":0}` per token, `{"type":"error",…}`
/// on failure, other event types for progress, and `data: [DONE]` at the end.
fn parse_worker_line(line: &str) -> WorkerLine {
    let line = line.trim_end_matches(['\r', '\n']);
    let Some(data) = line.strip_prefix("data:") else {
        return WorkerLine::Other;
    };
    let data = data.strip_prefix(' ').unwrap_or(data);
    if data == "[DONE]" {
        return WorkerLine::Done;
    }
    let Ok(event) = serde_json::from_str::<Value>(data) else {
        return WorkerLine::Other;
    };
    match event.get("type").and_then(|t| t.as_str()) {
        Some("token") => WorkerLine::Token(event["t"].as_str().unwrap_or_default().to_string()),
        Some("error") => WorkerLine::Error(
            event.get("message").and_then(|m| m.as_str()).unwrap_or("unknown error").to_string(),
        ),
        _ => WorkerLine::Other,
    }
}

#[async_trait::async_trait]
impl JobScheduler for SimpleScheduler {
    async fn schedule(&self, request: JobRequest) -> Result<ScheduleResult, SchedulerError> {
        let ctx = NarrationContext::new().with_job_id(&request.job_id);
        let model = &request.infer.model;

        with_narration_context(ctx, async move {
            n!("infer_schedule", "🔍 Finding worker for model '{}'", model);

            let (hive_id, worker) =
                self.worker_registry.find_best_worker_for_model(model).map_err(|e| {
                    n!("infer_no_worker", "❌ No available worker found for model '{}'", model);
                    match e {
                        NoSingleModel::NotFound => SchedulerError::NoWorkersAvailable { model: model.clone() },
                        NoSingleModel::Several(files) => {
                            SchedulerError::SeveralModels { model: model.clone(), files }
                        }
                    }
                })?;

            // Hives report a worker's port as its "instance"
            let worker_port: u16 = worker.instance.parse().map_err(|_| {
                SchedulerError::Other(format!("worker reported invalid port '{}'", worker.instance))
            })?;
            let worker_id = format!("{}-{}", worker.group, worker.instance);
            let worker_url = self.worker_url(&hive_id, worker_port);

            n!("infer_worker_sel", "✅ Selected worker '{}' on hive '{}' at {}", worker_id, hive_id, worker_url);

            Ok(ScheduleResult {
                hive_id,
                worker_id,
                worker_url,
                worker_port,
                model: worker.model.clone().unwrap_or_else(|| model.to_string()),
                device: worker.group.clone(),
            })
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worker_of_0_1_1_gets_every_field_it_requires() {
        let body = |request: Value| worker_body(serde_json::from_value(request).unwrap(), "pc");
        let messages = json!([{"role": "user", "content": "Hi"}]);
        assert_eq!(
            body(json!({"model": "m", "messages": messages})),
            json!({"operation": "infer", "hive_id": "pc", "model": "m", "prompt": "", "messages": messages,
                "max_tokens": 512, "temperature": 1.0})
        );
        assert_eq!(
            body(json!({"model": "m", "prompt": "Hi", "max_tokens": 3, "temperature": 0.0})),
            json!({"operation": "infer", "hive_id": "pc", "model": "m", "prompt": "Hi", "max_tokens": 3,
                "temperature": 0.0})
        );
    }

    #[test]
    fn parses_worker_events() {
        assert_eq!(
            parse_worker_line("data: {\"type\":\"token\",\"t\":\" hi\",\"i\":3}\n"),
            WorkerLine::Token(" hi".into())
        );
        assert_eq!(
            parse_worker_line("data: {\"type\":\"error\",\"code\":\"X\",\"message\":\"boom\"}"),
            WorkerLine::Error("boom".into())
        );
        assert_eq!(parse_worker_line("data: [DONE]\r\n"), WorkerLine::Done);
        assert_eq!(parse_worker_line("data:[DONE]"), WorkerLine::Done);
        assert_eq!(parse_worker_line("data: {\"type\":\"started\",\"job_id\":\"j\"}"), WorkerLine::Other);
        assert_eq!(parse_worker_line(""), WorkerLine::Other);
        assert_eq!(parse_worker_line(": keep-alive"), WorkerLine::Other);
    }

    #[test]
    fn extracts_host_from_hive_address() {
        assert_eq!(host_of("http://10.0.0.5:7835").as_deref(), Some("10.0.0.5"));
        assert_eq!(host_of("http://gaming-pc:7835/").as_deref(), Some("gaming-pc"));
        assert_eq!(host_of("gaming-pc").as_deref(), Some("gaming-pc"));
        assert_eq!(host_of("gaming-pc:7835").as_deref(), Some("gaming-pc"));
        assert_eq!(host_of(""), None);
    }
}
