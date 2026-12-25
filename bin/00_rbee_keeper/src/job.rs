//! The clients for the queen and for the hives, and the jobs that they start there

use anyhow::Result;
use rbee_contract::JobEvent;
use rbee_daemon::machines::INSTALL;
use rbee_daemon::Address;
use rbee_jobs::JobClient;
use serde::{de::DeserializeOwned, Serialize};
use std::future::Future;

use crate::{hives, queen, Tell};

fn client(Address { url, token }: Address, name: String, update: String) -> JobClient {
    let version = env!("CARGO_PKG_VERSION");
    JobClient { http: JobClient::http(), base_url: url, token, name, update, version }
}

/// Client for the queen of this machine. An error when it does not run.
pub(crate) fn queen_client() -> Result<JobClient> {
    Ok(client(queen::address()?, "queen".to_string(), format!("{INSTALL} && rbee queen restart")))
}

/// Client for the hive of the machine that the list calls `name`
pub(crate) fn hive_client(name: &str) -> Result<JobClient> {
    let machine = hives::find(name)?;
    Ok(client(machine.address()?, format!("hive '{name}'"), machine.update_command()))
}

/// The result of a job that needs no patience
pub(crate) async fn result<T: DeserializeOwned>(client: &JobClient, operation: &impl Serialize) -> Result<T> {
    Ok(client.start(operation).await?.finish(|_| ()).await?)
}

/// The result of a job that tells what it does, and is cancelled when `cancelled` completes
pub(crate) async fn follow<T: DeserializeOwned>(
    client: &JobClient,
    operation: &impl Serialize,
    cancelled: impl Future<Output = ()>,
    tell: Tell<'_>,
) -> Result<T> {
    let job = client.start(operation).await?;
    Ok(job.finish_unless(cancelled, |event| tell_progress(event, tell)).await?)
}

pub(crate) fn tell_progress(event: JobEvent, tell: Tell<'_>) {
    match event {
        JobEvent::Progress { message, percent: None } => tell(&message),
        JobEvent::Progress { message, percent: Some(percent) } => tell(&format!("{message} ({percent:.0}%)")),
        _ => {}
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use rbee_contract::{ErrorCode, JobError};
    use rbee_jobs::{protocol_layer, routes, JobCtx, Jobs, Policy};
    use serde_json::{json, Value};

    /// Client for a queen or hive with these routes
    pub(crate) async fn serve(routes: axum::Router) -> JobClient {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, routes.layer(protocol_layer("test"))).await.unwrap() });
        client(Address { url, token: None }, "queen".into(), String::new())
    }

    /// Client for a queen or hive whose jobs do this `work`
    pub(crate) async fn working<F>(work: fn(JobCtx) -> F) -> JobClient
    where
        F: Future<Output = Result<Value>> + Send + 'static,
    {
        let jobs = Jobs::default();
        let starter = jobs.clone();
        serve(routes(jobs, move |_: Value| starter.start(Policy::ToEnd, work))).await
    }

    #[tokio::test]
    async fn the_caller_gets_the_result_and_hears_the_progress() {
        let work = |ctx: JobCtx| async move {
            ctx.progress("Looking");
            ctx.percent("Downloading", 49.6);
            Ok(json!(7))
        };
        let mut told = Vec::new();
        let tell = &mut |text: &str| told.push(text.to_string());
        let result: u32 = follow(&working(work).await, &json!({}), std::future::pending(), tell).await.unwrap();
        assert_eq!((result, told), (7, vec!["Looking".to_string(), "Downloading (50%)".into()]));
    }

    #[tokio::test]
    async fn the_caller_gets_the_reason_of_a_failure() {
        let work = |_| async { Err(JobError::new(ErrorCode::NotFound, "no such model").into()) };
        let outcome = result::<()>(&working(work).await, &json!({})).await;
        assert_eq!(outcome.unwrap_err().to_string(), "no such model");
    }

    #[tokio::test]
    async fn a_cancelled_job_is_an_error_unless_it_was_done() {
        let cancelled = std::future::ready;
        let stops = |ctx: JobCtx| async move {
            ctx.cancel.cancelled().await;
            anyhow::bail!("stopped")
        };
        let outcome = follow::<()>(&working(stops).await, &json!({}), cancelled(()), &mut |_| ()).await;
        assert_eq!(outcome.unwrap_err().to_string(), "Cancelled");

        // Finishes its work in spite of the cancel
        let goes_on = |ctx: JobCtx| async move {
            ctx.cancel.cancelled().await;
            Ok(json!(null))
        };
        follow::<()>(&working(goes_on).await, &json!({}), cancelled(()), &mut |_| ()).await.unwrap();
    }
}
