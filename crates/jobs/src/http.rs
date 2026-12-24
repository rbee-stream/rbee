use crate::{Cancel, Jobs};
use axum::{
    extract::{rejection::JsonRejection, Path},
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{
        sse::{Event, KeepAlive, KeepAliveStream, Sse},
        IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use futures::{Stream, StreamExt};
use rbee_contract::{ErrorCode, JobAccepted, JobError, PROTOCOL};
use serde::de::DeserializeOwned;
use serde_json::json;
use std::convert::Infallible;
use std::time::Duration;
use tower_http::set_header::SetResponseHeaderLayer;
use tower_layer::Stack;

pub(crate) const PROTOCOL_HEADER: &str = "x-rbee-protocol";
pub(crate) const VERSION_HEADER: &str = "x-rbee-version";

const PULSE: Duration = Duration::from_secs(10);

/// The three job routes. `accept` starts the job for a request, or returns the id of one that already does the same.
/// The caller waits for it, so it must not do slow work itself.
pub fn routes<Op, A>(jobs: Jobs, accept: A) -> Router
where
    Op: DeserializeOwned + Send + 'static,
    A: Fn(Op) -> Result<String, JobError> + Clone + Send + Sync + 'static,
{
    let post_job = move |body: Result<Json<Op>, JsonRejection>| async move {
        let accepted = match body {
            Ok(Json(operation)) => accept(operation),
            Err(rejection) => Err(JobError::new(ErrorCode::InvalidRequest, rejection.body_text())),
        };
        match accepted {
            Ok(id) => Json(JobAccepted::new(id)).into_response(),
            Err(error) => refusal(&error),
        }
    };
    let cancelled = jobs.clone();
    let stream_job = move |Path(id): Path<String>, headers: HeaderMap| async move {
        let after =
            headers.get("last-event-id").and_then(|id| id.to_str().ok()?.parse().ok()).unwrap_or(0);
        match jobs.events(&id, after) {
            Some(events) => sse(events.map(|(number, event)| {
                let data = serde_json::to_string(&event).expect("a job event is JSON");
                Ok(Event::default().id(number.to_string()).data(data))
            }))
            .into_response(),
            None => unknown_job(&id),
        }
    };
    let cancel_job = move |Path(id): Path<String>| async move {
        match cancelled.cancel(&id).await {
            Some(Cancel::Ended(end)) => Json(end).into_response(),
            Some(Cancel::Cancelling) => {
                (StatusCode::ACCEPTED, Json(json!({"state": "cancelling"}))).into_response()
            }
            None => unknown_job(&id),
        }
    };
    Router::new()
        .route("/v1/jobs", post(post_job))
        .route("/v1/jobs/{id}/stream", get(stream_job))
        .route("/v1/jobs/{id}", axum::routing::delete(cancel_job))
}

fn unknown_job(id: &str) -> Response {
    refusal(&JobError::new(ErrorCode::NotFound, format!("Job '{id}' is not known here.")))
}

/// The answer to a request that is not accepted
pub fn refusal(error: &JobError) -> Response {
    let status =
        StatusCode::from_u16(error.code.http_status()).expect("ErrorCode has valid statuses");
    (status, Json(json!({"error": error.code, "message": error.message}))).into_response()
}

/// Server-sent events with a comment every 10 s without one, so that the reader can tell a quiet stream from a lost
/// connection.
pub fn sse<S>(events: S) -> Sse<KeepAliveStream<S>>
where
    S: Stream<Item = Result<Event, Infallible>> + Send + 'static,
{
    Sse::new(events).keep_alive(KeepAlive::new().interval(PULSE))
}

/// Puts the protocol number and `version`, that of the daemon, on every answer. Must be the outermost layer.
pub fn protocol_layer(
    version: &'static str,
) -> Stack<SetResponseHeaderLayer<HeaderValue>, SetResponseHeaderLayer<HeaderValue>> {
    let header =
        |name, value| SetResponseHeaderLayer::overriding(HeaderName::from_static(name), value);
    Stack::new(
        header(PROTOCOL_HEADER, HeaderValue::from(PROTOCOL)),
        header(VERSION_HEADER, HeaderValue::from_static(version)),
    )
}
