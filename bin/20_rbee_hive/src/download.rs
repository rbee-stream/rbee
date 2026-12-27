//! Downloads that a job can follow and cancel

use crate::VERSION;
use anyhow::{bail, Context, Result};
use axum::body::Bytes;
use rbee_contract::{ErrorCode, JobError};
use rbee_jobs::{client_builder, JobCtx};
use reqwest::{ClientBuilder, RequestBuilder, Response};
use serde::de::DeserializeOwned;
use std::future::Future;
use std::time::Duration;
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::time::timeout;

/// How long a server may send nothing
const STALL_LIMIT: Duration = Duration::from_secs(60);

/// The client for the internet. It uses the proxy that the environment names, if any.
pub(crate) fn client() -> ClientBuilder {
    client_builder().user_agent(format!("rbee-hive/{VERSION}")).connect_timeout(Duration::from_secs(10))
}

/// Send a request and wait for the start of its answer, whatever its status is.
pub(crate) async fn send(request: RequestBuilder, job: &JobCtx) -> Result<Response> {
    step(request.send(), job).await
}

/// The body of an answer, as JSON
pub(crate) async fn json<T: DeserializeOwned>(answer: Response, job: &JobCtx) -> Result<T> {
    step(answer.json(), job).await
}

/// The next part of the body of an answer
pub(crate) async fn chunk(answer: &mut Response, job: &JobCtx) -> Result<Option<Bytes>> {
    step(answer.chunk(), job).await
}

/// Write the body of an answer to `file`. A cancel of the job closes the connection.
pub(crate) async fn save(
    mut answer: Response,
    file: &mut (impl AsyncWrite + Unpin),
    name: &str,
    job: &JobCtx,
) -> Result<()> {
    let total = answer.content_length().filter(|total| *total > 0);
    let mut saved = 0;
    while let Some(part) = chunk(&mut answer, job).await? {
        file.write_all(&part).await.with_context(|| format!("Could not save {name}"))?;
        saved += part.len() as u64;
        let message = format!("Downloading {name}");
        match total {
            Some(total) => job.percent(message, (saved as f64 / total as f64 * 100.0) as f32),
            None => job.progress(message),
        }
    }
    file.flush().await.with_context(|| format!("Could not save {name}"))
}

async fn step<T>(work: impl Future<Output = reqwest::Result<T>>, job: &JobCtx) -> Result<T> {
    let lost = |reason: String| JobError::new(ErrorCode::Unavailable, reason);
    match job.cancel.run_until_cancelled(timeout(STALL_LIMIT, work)).await {
        None => bail!("Cancelled"),
        Some(Err(_)) => Err(lost(format!("The server sent nothing for {} s", STALL_LIMIT.as_secs())).into()),
        Some(Ok(result)) => result.map_err(|error| lost(format!("{:#}", anyhow::Error::from(error))).into()),
    }
}
