//! A queen or hive of a test

use anyhow::Result;
use axum::Router;
use rbee_daemon::Address;
use rbee_jobs::{protocol_layer, routes, JobClient, JobCtx, Jobs, Policy};
use serde_json::Value;
use std::future::Future;

/// Client for one with these routes
pub async fn serve(routes: Router) -> JobClient {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, routes.layer(protocol_layer())).await.unwrap() });
    crate::client(Address { url, token: None }, "queen".into(), String::new())
}

/// Client for one whose jobs do this `work`
pub async fn working<F>(work: fn(JobCtx) -> F) -> JobClient
where
    F: Future<Output = Result<Value>> + Send + 'static,
{
    let jobs = Jobs::default();
    let starter = jobs.clone();
    serve(routes(jobs, move |_: Value| starter.start(Policy::ToEnd, work))).await
}
