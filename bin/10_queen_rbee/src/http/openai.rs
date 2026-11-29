//! OpenAI-compatible API: `GET /v1/models` and `POST /v1/chat/completions`
//!
//! Requests are scheduled on the same workers as `rbee infer`. Streaming responses use
//! `chat.completion.chunk` events ending in `data: [DONE]`, like the OpenAI API.
//!
//! Messages are passed to the worker, which renders them with the model's chat template.
//! The flattened "role: content" prompt is only used by workers without template support.

use super::jobs::SchedulerState;
use axum::{
    extract::State,
    http::StatusCode,
    response::{
        sse::{Event, Sse},
        IntoResponse, Response,
    },
    Json,
};
use queen_rbee_scheduler::{JobRequest, JobScheduler, SchedulerError, SimpleScheduler};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const DEFAULT_MAX_TOKENS: u32 = 512;

/// One chat message
#[derive(Debug, Deserialize)]
pub struct ChatMessage {
    /// "system", "user" or "assistant"
    pub role: String,
    /// Message text
    pub content: String,
}

/// Body of `POST /v1/chat/completions` (fields rbee doesn't support are ignored)
#[derive(Debug, Deserialize)]
pub struct ChatCompletionRequest {
    /// Model id, as listed by `GET /v1/models`
    pub model: String,
    /// Conversation so far
    pub messages: Vec<ChatMessage>,
    /// Maximum tokens to generate
    #[serde(default, alias = "max_completion_tokens")]
    pub max_tokens: Option<u32>,
    /// Sampling temperature (default 1.0)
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
pub enum Stop {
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
pub async fn handle_list_models(State(state): State<SchedulerState>) -> Json<Value> {
    let models: BTreeSet<String> =
        state.hive_registry.get_all_workers().into_iter().filter_map(|w| w.model).collect();
    Json(json!({
        "object": "list",
        "data": models
            .into_iter()
            .map(|id| json!({"id": id, "object": "model", "created": 0, "owned_by": "rbee"}))
            .collect::<Vec<_>>(),
    }))
}

/// `POST /v1/chat/completions`
pub async fn handle_chat_completions(
    State(state): State<SchedulerState>,
    Json(req): Json<ChatCompletionRequest>,
) -> Response {
    if req.messages.is_empty() {
        return error(StatusCode::BAD_REQUEST, "invalid_request_error", "messages must not be empty");
    }

    let id = format!("chatcmpl-{}", uuid::Uuid::new_v4().simple());
    let job = JobRequest {
        job_id: id.clone(),
        model: req.model.clone(),
        // Fallback for workers that ignore `messages`
        prompt: flatten_messages(&req.messages),
        max_tokens: req.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS),
        temperature: req.temperature.unwrap_or(1.0),
        top_p: req.top_p,
        top_k: None,
        messages: Some(
            req.messages
                .iter()
                .map(|m| operations_contract::ChatMessage { role: m.role.clone(), content: m.content.clone() })
                .collect(),
        ),
        stop: req.stop.clone().map(Stop::into_vec).unwrap_or_default(),
        seed: req.seed,
        repetition_penalty: None,
    };

    let scheduler = SimpleScheduler::new(state.hive_registry.clone());
    let scheduled = match scheduler.schedule(job.clone()).await {
        Ok(s) => s,
        Err(e @ SchedulerError::NoWorkersAvailable { .. }) => {
            return error(StatusCode::NOT_FOUND, "model_not_found", &e.to_string())
        }
        Err(e) => return error(StatusCode::SERVICE_UNAVAILABLE, "server_error", &e.to_string()),
    };

    // Run generation in its own task; tokens arrive on this channel. The channel is
    // bounded, so a slow client slows the worker stream instead of buffering everything.
    let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(64);
    let generation = tokio::spawn(async move {
        scheduler
            .execute_job(scheduled, job, |text| {
                let tx = tx.clone();
                async move {
                    tx.send(text)
                        .await
                        .map_err(|_| SchedulerError::Other("client disconnected".to_string()))
                }
            })
            .await
    });

    let created = chrono::Utc::now().timestamp();
    let model = req.model;

    if !req.stream {
        let mut content = String::new();
        while let Some(text) = rx.recv().await {
            content.push_str(&text);
        }
        return match generation.await {
            Ok(Ok(())) => Json(json!({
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
            .into_response(),
            Ok(Err(e)) => error(StatusCode::BAD_GATEWAY, "server_error", &e.to_string()),
            Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, "server_error", &e.to_string()),
        };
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
        while let Some(text) = rx.recv().await {
            yield Ok(Event::default().data(chunk(json!({"content": text}), None)));
        }
        match generation.await {
            Ok(Ok(())) => yield Ok(Event::default().data(chunk(json!({}), Some("stop")))),
            Ok(Err(e)) => yield Ok(Event::default().data(
                json!({"error": {"message": e.to_string(), "type": "server_error"}}).to_string(),
            )),
            Err(e) => yield Ok(Event::default().data(
                json!({"error": {"message": e.to_string(), "type": "server_error"}}).to_string(),
            )),
        }
        yield Ok(Event::default().data("[DONE]"));
    };

    Sse::new(stream).into_response()
}

/// Turn chat messages into one prompt for workers that have no chat template
fn flatten_messages(messages: &[ChatMessage]) -> String {
    let mut prompt = String::new();
    for m in messages {
        prompt.push_str(&m.role);
        prompt.push_str(": ");
        prompt.push_str(m.content.trim());
        prompt.push('\n');
    }
    prompt.push_str("assistant:");
    prompt
}

fn error(status: StatusCode, kind: &str, message: &str) -> Response {
    (status, Json(json!({"error": {"message": message, "type": kind}}))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flattens_messages_into_a_transcript() {
        let messages = vec![
            ChatMessage { role: "system".into(), content: "Be brief.".into() },
            ChatMessage { role: "user".into(), content: " Hi \n".into() },
        ];
        assert_eq!(flatten_messages(&messages), "system: Be brief.\nuser: Hi\nassistant:");
    }
}
