//! OpenAI-compatible API: `GET /v1/models` and `POST /v1/chat/completions`
//!
//! Only translates: a request goes the same way as `rbee infer`, and the worker renders the messages with the chat
//! template of its model.

use crate::{placement, QueenState};
use axum::{
    extract::{rejection::JsonRejection, State},
    http::StatusCode,
    response::{sse::Event, IntoResponse, Response},
    Json,
};
use rbee_contract::{ChatMessage, ErrorCode, Finish, InferReport, InferRequest, Input, JobEvent, Role, Sampling, PULSE};
use rbee_jobs::{sse, ClientError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::convert::Infallible;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

/// `GET /v1/models`: the models that a worker can answer with now
pub(crate) async fn handle_list_models(State(state): State<QueenState>) -> Json<Value> {
    let machines = state.machines.snapshot().machines;
    let model = |id| json!({"id": id, "object": "model", "created": 0, "owned_by": "rbee"});
    let models: Vec<Value> = placement::models(&machines).into_iter().map(model).collect();
    Json(json!({"object": "list", "data": models}))
}

/// Body of `POST /v1/chat/completions`, as far as rbee can do it
#[derive(Deserialize)]
struct ChatRequest {
    model: String,
    messages: Vec<Message>,
    max_tokens: Option<u32>,
    /// The newer name of `max_tokens`
    max_completion_tokens: Option<u32>,
    temperature: Option<f32>,
    top_p: Option<f32>,
    stop: Option<Stop>,
    seed: Option<i64>,
    stream: Option<bool>,
    stream_options: Option<StreamOptions>,
}

#[derive(Deserialize)]
struct Message {
    role: String,
    content: Option<Content>,
}

#[derive(Deserialize)]
#[serde(untagged, expecting = "content must be a text or a list of parts")]
enum Content {
    Text(String),
    Parts(Vec<Part>),
}

#[derive(Deserialize)]
struct Part {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged, expecting = "stop must be a text or a list of texts")]
enum Stop {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
struct StreamOptions {
    include_usage: Option<bool>,
}

/// How the answer is sent
#[derive(Debug, PartialEq)]
struct Form {
    stream: bool,
    /// The stream tells the usage at its end
    usage: bool,
}

/// A request that is refused, and the field it is about
#[derive(Debug, PartialEq)]
struct Refusal {
    message: String,
    param: Option<&'static str>,
}

/// The field with which a request asks for something that rbee does not do
fn unsupported(body: &Value) -> Option<&'static str> {
    let empty = |value: &Value| match value {
        Value::Null => true,
        Value::Array(list) => list.is_empty(),
        Value::Object(map) => map.is_empty(),
        _ => false,
    };
    let off = |value: &Value| value.is_null() || value == false;
    let number = |value: &Value, default: f64| value.is_null() || value.as_f64() == Some(default);
    // Without tools these two ask for nothing.
    let no_choice = |value: &Value| value.is_null() || value == "none" || value == "auto";
    let format = &body["response_format"];
    let messages = body["messages"].as_array().into_iter().flatten();
    let no_calls = |message: &Value| {
        empty(&message["tool_calls"]) && empty(&message["function_call"]) && message["role"] != "tool"
    };
    let fields = [
        ("tools", empty(&body["tools"])),
        ("tool_choice", no_choice(&body["tool_choice"])),
        ("functions", empty(&body["functions"])),
        ("function_call", no_choice(&body["function_call"])),
        ("messages.tool_calls", messages.into_iter().all(no_calls)),
        ("response_format", format.is_null() || format["type"] == "text"),
        ("n", number(&body["n"], 1.0)),
        ("logprobs", off(&body["logprobs"])),
        ("top_logprobs", number(&body["top_logprobs"], 0.0)),
        ("logit_bias", empty(&body["logit_bias"])),
        ("frequency_penalty", number(&body["frequency_penalty"], 0.0)),
        ("presence_penalty", number(&body["presence_penalty"], 0.0)),
    ];
    fields.into_iter().find(|(_, supported)| !supported).map(|(field, _)| field)
}

fn role_of(name: &str) -> Result<Role, Refusal> {
    match name {
        // The newer name of the system text
        "system" | "developer" => Ok(Role::System),
        "user" => Ok(Role::User),
        "assistant" => Ok(Role::Assistant),
        _ => {
            let message = format!("The role of a message is system, developer, user or assistant, not '{name}'");
            Err(Refusal { message, param: Some("messages") })
        }
    }
}

fn text_of(content: Option<Content>) -> Result<String, Refusal> {
    let parts = match content {
        None => return Ok(String::new()),
        Some(Content::Text(text)) => return Ok(text),
        Some(Content::Parts(parts)) => parts,
    };
    let text = |part: Part| match part.text {
        Some(text) if part.kind == "text" => Ok(text),
        _ => {
            let message = format!("A message can only have parts of type 'text' with a text, not '{}'", part.kind);
            Err(Refusal { message, param: Some("messages") })
        }
    };
    Ok(parts.into_iter().map(text).collect::<Result<Vec<_>, _>>()?.join("\n"))
}

fn translate(body: Value) -> Result<(InferRequest, Form), Refusal> {
    if let Some(field) = unsupported(&body) {
        return Err(Refusal { message: format!("rbee does not support this value of '{field}'"), param: Some(field) });
    }
    let request: ChatRequest =
        serde_json::from_value(body).map_err(|error| Refusal { message: error.to_string(), param: None })?;
    if request.messages.is_empty() {
        return Err(Refusal { message: "messages must not be empty".into(), param: Some("messages") });
    }
    let message = |Message { role, content }| Ok(ChatMessage { role: role_of(&role)?, content: text_of(content)? });
    let messages = request.messages.into_iter().map(message).collect::<Result<_, _>>()?;
    let sampling = Sampling {
        max_tokens: request.max_completion_tokens.or(request.max_tokens),
        temperature: request.temperature,
        top_p: request.top_p,
        stop: match request.stop {
            None => Vec::new(),
            Some(Stop::One(stop)) => vec![stop],
            Some(Stop::Many(stops)) => stops,
        },
        // Any number is a seed.
        seed: request.seed.map(|seed| seed as u64),
        ..Default::default()
    };
    let form = Form {
        stream: request.stream.unwrap_or(false),
        usage: request.stream_options.and_then(|options| options.include_usage).unwrap_or(false),
    };
    Ok((InferRequest { model: request.model, input: Input::Messages { messages }, sampling }, form))
}

fn finish_reason(report: &InferReport) -> &'static str {
    match report.finish {
        Finish::Stop => "stop",
        Finish::Length => "length",
    }
}

fn usage(report: &InferReport) -> Value {
    json!({
        "prompt_tokens": report.prompt_tokens,
        "completion_tokens": report.completion_tokens,
        "total_tokens": report.prompt_tokens + report.completion_tokens,
    })
}

/// The status and body for a request that is refused or failed
fn error(status: u16, message: &str, param: Option<&str>) -> (StatusCode, Json<Value>) {
    let kind = if status < 500 { "invalid_request_error" } else { "server_error" };
    let code = (status == 404).then_some("model_not_found");
    let body = json!({"error": {"message": message, "type": kind, "param": param, "code": code}});
    (StatusCode::from_u16(status).expect("the statuses are fixed"), Json(body))
}

fn failure(error_of_job: &ClientError) -> (StatusCode, Json<Value>) {
    match error_of_job {
        // A client that went away gets no answer, so the queen itself cancelled it.
        ClientError::Cancelled => error(ErrorCode::Unavailable.http_status(), "The queen is stopping", None),
        other => error(other.code().http_status(), &other.to_string(), None),
    }
}

/// `POST /v1/chat/completions`. The answer starts at the first token, so that an earlier failure has its own status. A
/// stream does not wait longer than [`PULSE`] for that: a worker that wakes up can take minutes, and the client or a proxy
/// would take the connection for dead.
pub(crate) async fn handle_chat_completions(
    State(state): State<QueenState>,
    body: Result<Json<Value>, JsonRejection>,
) -> Response {
    let translated = match body {
        Ok(Json(body)) => translate(body),
        Err(rejection) => Err(Refusal { message: rejection.body_text(), param: None }),
    };
    let (request, form) = match translated {
        Ok(translated) => translated,
        Err(Refusal { message, param }) => {
            return error(ErrorCode::InvalidRequest.http_status(), &message, param).into_response()
        }
    };
    let id = format!("chatcmpl-{}", uuid::Uuid::new_v4().simple());
    let created = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let model = request.model.clone();

    // Its own task, because the work must be followed to its end when the client goes away. That drops `client`.
    let cancel: CancellationToken = state.stopping.child_token();
    let client = cancel.clone().drop_guard();
    let (sender, mut texts) = mpsc::unbounded_channel();
    let answer = tokio::spawn(async move {
        // Nobody listens any more after a cancel.
        let on_event = |event| {
            if let JobEvent::Token { text } = event {
                let _ = sender.send(text);
            }
        };
        state.infer(request, None, None, &cancel, on_event).await
    });
    let end = async move { answer.await.expect("an inference does not panic") };

    if !form.stream {
        let mut content = String::new();
        while let Some(text) = texts.recv().await {
            content.push_str(&text);
        }
        let report = match end.await {
            Ok(report) => report,
            Err(error) => return failure(&error).into_response(),
        };
        drop(client);
        let message = json!({"role": "assistant", "content": content});
        return Json(json!({
            "id": id,
            "object": "chat.completion",
            "created": created,
            "model": model,
            "choices": [{"index": 0, "message": message, "finish_reason": finish_reason(&report)}],
            "usage": usage(&report),
        }))
        .into_response();
    }

    let chunk = move |choices: Value, usage: Value| {
        let mut chunk = json!({
            "id": id,
            "object": "chat.completion.chunk",
            "created": created,
            "model": model,
            "choices": choices,
        });
        if form.usage {
            chunk["usage"] = usage;
        }
        Ok::<_, Infallible>(Event::default().data(chunk.to_string()))
    };
    let choice = |delta: Value, finish: Option<&str>| json!([{"index": 0, "delta": delta, "finish_reason": finish}]);

    let first = timeout(PULSE, texts.recv()).await;
    // Without a text it has ended already.
    let mut end = Box::pin(end);
    let ended = if let Ok(None) = first { Some(end.as_mut().await) } else { None };
    if let Some(Err(error)) = &ended {
        return failure(error).into_response();
    }
    sse(async_stream::stream! {
        let _client = client;
        yield chunk(choice(json!({"role": "assistant", "content": ""}), None), Value::Null);
        let mut next = match first {
            Ok(first) => first,
            Err(_) => texts.recv().await,
        };
        while let Some(text) = next {
            yield chunk(choice(json!({"content": text}), None), Value::Null);
            next = texts.recv().await;
        }
        let ended = match ended {
            Some(ended) => ended,
            None => end.await,
        };
        match ended {
            Ok(report) => {
                yield chunk(choice(json!({}), Some(finish_reason(&report))), Value::Null);
                if form.usage {
                    yield chunk(json!([]), usage(&report));
                }
                yield Ok(Event::default().data("[DONE]"));
            }
            Err(error) => yield Ok(Event::default().data(failure(&error).1.to_string())),
        }
    })
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A request with these fields besides
    fn with(more: Value) -> Value {
        let mut body = json!({"model": "m", "messages": [{"role": "user", "content": "Hi"}]});
        body.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        body
    }

    fn sampling(more: Value) -> Sampling {
        translate(with(more)).unwrap().0.sampling
    }

    #[test]
    fn a_content_is_a_text_or_parts_or_nothing() {
        let messages = json!([
            {"role": "system", "content": [{"type": "text", "text": "Be"}, {"type": "text", "text": "brief"}]},
            {"role": "assistant", "content": null},
            {"role": "assistant"},
            {"role": "user", "content": "Hi", "name": "ann"},
            {"role": "developer", "content": "In Dutch"},
        ]);
        let (request, _) = translate(with(json!({"messages": messages}))).unwrap();
        let message = |role, content: &str| ChatMessage { role, content: content.into() };
        let expected = vec![
            message(Role::System, "Be\nbrief"),
            message(Role::Assistant, ""),
            message(Role::Assistant, ""),
            message(Role::User, "Hi"),
            message(Role::System, "In Dutch"),
        ];
        assert_eq!(request.input, Input::Messages { messages: expected });
    }

    #[test]
    fn settings_have_the_names_and_forms_of_openai() {
        assert_eq!(sampling(json!({})), Sampling::default());
        assert_eq!(sampling(json!({"max_tokens": 7})).max_tokens, Some(7));
        assert_eq!(sampling(json!({"max_completion_tokens": 8})).max_tokens, Some(8));
        assert_eq!(sampling(json!({"max_tokens": 7, "max_completion_tokens": 8})).max_tokens, Some(8));
        assert_eq!(sampling(json!({"stop": "a"})).stop, ["a"]);
        assert_eq!(sampling(json!({"stop": ["a", "b"]})).stop, ["a", "b"]);
        assert_eq!(sampling(json!({"stop": null, "seed": 3})), Sampling { seed: Some(3), ..Default::default() });
        assert!(sampling(json!({"seed": -1})).seed.is_some());
        let sampled = sampling(json!({"temperature": 0.5, "top_p": 0.25}));
        assert_eq!((sampled.temperature, sampled.top_p), (Some(0.5), Some(0.25)));

        let form = |more| translate(with(more)).unwrap().1;
        assert_eq!(form(json!({"stream": null, "stream_options": null})), Form { stream: false, usage: false });
        let usage = json!({"stream": true, "stream_options": {"include_usage": true}});
        assert_eq!(form(usage), Form { stream: true, usage: true });
    }

    #[test]
    fn what_rbee_can_not_do_is_refused() {
        let tool = json!([{"type": "function", "function": {"name": "f"}}]);
        for (field, value) in [
            ("tools", tool.clone()),
            ("tool_choice", json!("required")),
            ("functions", json!([{"name": "f"}])),
            ("function_call", json!({"name": "f"})),
            ("response_format", json!({"type": "json_object"})),
            ("response_format", json!({"type": "json_schema", "json_schema": {}})),
            ("n", json!(2)),
            ("logprobs", json!(true)),
            ("top_logprobs", json!(3)),
            ("logit_bias", json!({"5": 1})),
            ("frequency_penalty", json!(0.5)),
            ("presence_penalty", json!(-1)),
        ] {
            let refusal = translate(with(json!({ field: value }))).unwrap_err();
            assert_eq!(refusal.param, Some(field), "{refusal:?}");
        }
        let image = json!([{"type": "image_url", "image_url": {"url": "data:"}}]);
        for (message, param) in [
            (json!({"role": "user", "content": image}), "messages"),
            (json!({"role": "critic", "content": "Hi"}), "messages"),
            (json!({"role": "User", "content": "Hi"}), "messages"),
            (json!({"role": "assistant", "content": null, "tool_calls": tool}), "messages.tool_calls"),
            (json!({"role": "tool", "content": "1", "tool_call_id": "x"}), "messages.tool_calls"),
        ] {
            let refusal = translate(with(json!({"messages": [message]}))).unwrap_err();
            assert_eq!(refusal.param, Some(param), "{refusal:?}");
        }
        for (body, message) in [
            (with(json!({"messages": []})), "messages must not be empty"),
            (json!({"messages": [{"role": "user", "content": "Hi"}]}), "missing field `model`"),
            (with(json!({"stop": 3})), "stop must be a text or a list of texts"),
            (with(json!({"messages": [{"role": "user", "content": 3}]})), "content must be a text or a list of parts"),
        ] {
            assert_eq!(translate(body).unwrap_err().message, message);
        }
    }

    #[test]
    fn fields_that_ask_for_nothing_are_accepted() {
        for body in [
            json!({"tools": [], "tool_choice": "auto", "functions": [], "function_call": "none"}),
            json!({"tools": null, "tool_choice": null, "response_format": null, "n": null, "logprobs": null}),
            json!({"response_format": {"type": "text"}, "n": 1, "logprobs": false, "top_logprobs": 0, "logit_bias": {}}),
            json!({"frequency_penalty": 0, "presence_penalty": 0.0, "user": "x", "store": false}),
            json!({"messages": [{"role": "assistant", "content": "Hi", "tool_calls": []}]}),
        ] {
            assert!(translate(with(body.clone())).is_ok(), "{body}");
        }
    }
}
