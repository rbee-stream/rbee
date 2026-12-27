//! Jobs over HTTP: how a daemon runs them ([`Jobs`], [`routes`]) and how another program follows them ([`JobClient`]).
//!
//! `POST /v1/jobs` starts the work at once, `GET /v1/jobs/{id}/stream` sends its events from the first one on, as
//! often as asked, and `DELETE /v1/jobs/{id}` cancels it. A job has exactly one end, after its work has stopped.
//!
//! Queen, hive and worker also take their log, signals, connection options, refusals and the end of their server from here.

/// All programs of rbee have the same.
const VERSION: &str = env!("CARGO_PKG_VERSION");

mod auth;
mod client;
mod http;
mod serve;
mod server;

pub use auth::{bearer, hex, new_secret, same_secret};
pub use client::{client_builder, sse_events, ClientError, JobClient, RemoteJob, StreamError};
pub use http::{protocol_layer, refusal, routes, sse, Body};
pub use serve::{drain, log_to_stderr, serve, stderr_layer, stop_on_signals, DRAIN};
pub use server::{Cancel, JobCtx, Jobs, Policy};
