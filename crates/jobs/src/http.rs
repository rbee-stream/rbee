use crate::{Cancel, Jobs};
use axum::{
    extract::{FromRequest, Path, Request},
    http::{
        header::{HeaderMap, HeaderName, HeaderValue, WWW_AUTHENTICATE},
        StatusCode,
    },
    response::{
        sse::{Event, KeepAlive, KeepAliveStream, Sse},
        IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use futures::{Stream, StreamExt};
use rbee_contract::{
    ErrorCode, JobAccepted, JobError, Refusal, PROTOCOL, PROTOCOL_HEADER, PULSE, VERSION_HEADER,
};
use serde::de::DeserializeOwned;
use serde_json::json;
use std::convert::Infallible;
use tower_http::set_header::SetResponseHeaderLayer;
use tower_layer::Stack;

/// The JSON body of a request that changes something. When it is refused, the answer tells why.
pub struct Body<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Body<T> {
    type Rejection = Response;

    async fn from_request(request: Request, state: &S) -> Result<Self, Response> {
        let invalid = |message| refusal(JobError::new(ErrorCode::InvalidRequest, message));
        // A program of another protocol takes the answer for a failure, so the request may do nothing. Other clients
        // send no number.
        if let Some(theirs) = request.headers().get(PROTOCOL_HEADER) {
            if *theirs != HeaderValue::from(PROTOCOL) {
                let theirs = String::from_utf8_lossy(theirs.as_bytes());
                return Err(invalid(format!(
                    "The request is of protocol {theirs} and this program of {PROTOCOL}. Update the older one."
                )));
            }
        }
        let body = Json::from_request(request, state).await;
        body.map(|Json(body)| Self(body)).map_err(|rejection| invalid(rejection.body_text()))
    }
}

/// The three job routes. `accept` starts the job for a request, or returns the id of one that already does the same.
/// The caller waits for it, so it must not do slow work itself.
pub fn routes<Op, A>(jobs: Jobs, accept: A) -> Router
where
    Op: DeserializeOwned + Send + 'static,
    A: Fn(Op) -> Result<String, JobError> + Clone + Send + Sync + 'static,
{
    let post_job = move |Body(operation): Body<Op>| async move {
        match accept(operation) {
            Ok(id) => Json(JobAccepted::new(id)).into_response(),
            Err(error) => refusal(error),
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
    refusal(JobError::new(ErrorCode::NotFound, format!("Job '{id}' is not known here.")))
}

/// The answer to a request that is not accepted
pub fn refusal(refusal: impl Into<Refusal>) -> Response {
    let refusal = refusal.into();
    let status =
        StatusCode::from_u16(refusal.error.http_status()).expect("a code has a valid status");
    let mut answer = (status, Json(refusal)).into_response();
    if status == StatusCode::UNAUTHORIZED {
        answer.headers_mut().insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    }
    answer
}

/// Server-sent events, with a comment for each [`PULSE`] without one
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
