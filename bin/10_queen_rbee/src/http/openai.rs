//! OpenAI-compatible API: `GET /v1/models` and `POST /v1/chat/completions`
//!
//! Requests are scheduled on the same workers as `rbee infer`. Streaming responses use
//! `chat.completion.chunk` events ending in `data: [DONE]`, like the OpenAI API.
//!
//! Messages are passed to the worker, which renders them with the model's chat template.

use crate::QueenState;
use axum::{
    extract::State,
    http::StatusCode,
    response::{
        sse::{Event, Sse},
        IntoResponse, Response,
    },
    Json,
};
use futures::{pin_mut, Stream, StreamExt};
use queen_rbee_scheduler::ScheduleResult;
use rbee_contract::{ChatMessage, ErrorCode, InferRequest, Input, JobError, JobEvent, MachineState, Sampling, WorkerState};
use rbee_jobs::ClientError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// Body of `POST /v1/chat/completions` (fields rbee doesn't support are ignored)
#[derive(Debug, Deserialize)]
pub(crate) struct ChatCompletionRequest {
    /// Model id, as listed by `GET /v1/models`
    pub model: String,
    /// Conversation so far
    pub messages: Vec<ChatMessage>,
    /// Maximum tokens to generate
    #[serde(default, alias = "max_completion_tokens")]
    pub max_tokens: Option<u32>,
    /// Sampling temperature
    #[serde(default)]
    pub temperature: Option<f32>,
    /// Nucleus sampling
    #[serde(default)]
    pub top_p: Option<f32>,
    /// Stream the response as server-sent events
    #[serde(default)]
    pub stream: bool,
    /// Up to 4 strings at which to stop generating
    #[serde(default)]
    pub stop: Option<Stop>,
    /// Sampling seed
    #[serde(default)]
    pub seed: Option<u64>,
}

/// OpenAI accepts `stop` as a single string or a list
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(crate) enum Stop {
    /// One stop string
    One(String),
    /// Several stop strings
    Many(Vec<String>),
}

impl Stop {
    fn into_vec(self) -> Vec<String> {
        match self {
            Stop::One(s) => vec![s],
            Stop::Many(v) => v,
        }
    }
}

/// `GET /v1/models` - models served by at least one online worker
pub(crate) async fn handle_list_models(State(state): State<QueenState>) -> Json<Value> {
    let workers = state.machines.snapshot().machines.into_iter().flat_map(|machine| match machine.state {
        MachineState::Online { snapshot, .. } => snapshot.workers,
        MachineState::Connecting | MachineState::Offline { .. } => vec![],
    });
    let models: BTreeSet<String> =
        workers.filter(|worker| worker.state == WorkerState::Ready).map(|worker| worker.model).collect();
    Json(json!({
        "object": "list",
        "data": models
            .into_iter()
            .map(|id| json!({"id": id, "object": "model", "created": 0, "owned_by": "rbee"}))
            .collect::<Vec<_>>(),
    }))
}

/// `POST /v1/chat/completions`
pub(crate) async fn handle_chat_completions(
    State(state): State<QueenState>,
    Json(req): Json<ChatCompletionRequest>,
) -> Response {
    if req.messages.is_empty() {
        return error(StatusCode::BAD_REQUEST, "invalid_request_error", "messages must not be empty");
    }

    let id = format!("chatcmpl-{}", uuid::Uuid::new_v4().simple());
    let infer = InferRequest {
        model: req.model.clone(),
        input: Input::Messages { messages: req.messages },
        sampling: Sampling {
            max_tokens: req.max_tokens,
            temperature: req.temperature,
            top_p: req.top_p,
            stop: req.stop.map(Stop::into_vec).unwrap_or_default(),
            seed: req.seed,
            ..Default::default()
        },
    };

    let scheduled = match state.schedule(&infer).await {
        Ok(s) => s,
        Err(e) => {
            let (status, kind) = match e.code {
                ErrorCode::NotFound => (StatusCode::NOT_FOUND, "model_not_found"),
                ErrorCode::InvalidRequest => (StatusCode::BAD_REQUEST, "invalid_request_error"),
                _ => (StatusCode::SERVICE_UNAVAILABLE, "server_error"),
            };
            return error(status, kind, &e.message);
        }
    };
    let tokens = tokens(state, scheduled, infer);

    let created = chrono::Utc::now().timestamp();
    let model = req.model;

    if !req.stream {
        let mut content = String::new();
        pin_mut!(tokens);
        while let Some(token) = tokens.next().await {
            match token {
                Ok(text) => content.push_str(&text),
                Err(e) => return error(StatusCode::BAD_GATEWAY, "server_error", &e.to_string()),
            }
        }
        return Json(json!({
            "id": id,
            "object": "chat.completion",
            "created": created,
            "model": model,
            "choices": [{
                "index": 0,
                "message": {"role": "assistant", "content": content},
                "finish_reason": "stop",
            }],
        }))
        .into_response();
    }

    let chunk = move |delta: Value, finish_reason: Option<&str>| {
        json!({
            "id": id,
            "object": "chat.completion.chunk",
            "created": created,
            "model": model,
            "choices": [{"index": 0, "delta": delta, "finish_reason": finish_reason}],
        })
        .to_string()
    };

    let stream = async_stream::stream! {
        yield Ok::<_, std::convert::Infallible>(Event::default().data(chunk(json!({"role": "assistant"}), None)));
        pin_mut!(tokens);
        let mut failure = None;
        while let Some(token) = tokens.next().await {
            match token {
                Ok(text) => yield Ok(Event::default().data(chunk(json!({"content": text}), None))),
                Err(e) => failure = Some(e.to_string()),
            }
        }
        yield Ok(Event::default().data(match failure {
            None => chunk(json!({}), Some("stop")),
            Some(message) => json!({"error": {"message": message, "type": "server_error"}}).to_string(),
        }));
        yield Ok(Event::default().data("[DONE]"));
    };

    Sse::new(stream).into_response()
}

/// The answer as the worker generates it. Dropping the stream, as when the client goes away, cancels the work.
fn tokens(
    state: QueenState,
    scheduled: ScheduleResult,
    request: InferRequest,
) -> impl Stream<Item = Result<String, ClientError>> {
    async_stream::try_stream! {
        let (mut job, _in_flight) = state.infer(scheduled, request).await?;
        while let Some(event) = state.stopping.run_until_cancelled(job.next()).await.unwrap_or_else(|| Err(stopped()))? {
            if let JobEvent::Token { text } = event {
                yield text;
            }
        }
    }
}

fn stopped() -> ClientError {
    ClientError::Failed(JobError::new(ErrorCode::Unavailable, "The queen is stopping"))
}

fn error(status: StatusCode, kind: &str, message: &str) -> Response {
    (status, Json(json!({"error": {"message": message, "type": kind}}))).into_response()
}
