//! The clients for queen and hives, and the jobs that they start there

use anyhow::Result;
use rbee_contract::JobEvent;
use rbee_daemon::machines::update_command;
use rbee_daemon::{Address, HIVE};
use rbee_jobs::JobClient;
use serde::{de::DeserializeOwned, Serialize};
use std::future::Future;

use crate::{hives, Tell};

/// Client for the queen or hive at an address. `update` is the command that updates it.
pub fn client(Address { url, token }: Address, name: String, update: String) -> JobClient {
    JobClient { http: JobClient::http(), base_url: url, token, name, update }
}

/// Client for the hive of a machine on the list
pub fn hive_client(name: &str) -> Result<JobClient> {
    let name = &hives::own_name(name)?;
    Ok(client(hives::address(name)?, format!("hive '{name}'"), update_command(name, &HIVE)))
}

/// The result of a job that needs no patience
pub async fn result<T: DeserializeOwned>(client: &JobClient, operation: &impl Serialize) -> Result<T> {
    Ok(client.start(operation).await?.finish(|_| ()).await?)
}

/// The result of a job that tells what it does, and is cancelled when `cancelled` completes
pub async fn follow<T: DeserializeOwned>(
    client: &JobClient,
    operation: &impl Serialize,
    cancelled: impl Future<Output = ()>,
    tell: Tell<'_>,
) -> Result<T> {
    let job = client.start(operation).await?;
    Ok(job.finish_unless(cancelled, |event| tell_progress(event, tell)).await?)
}

fn tell_progress(event: JobEvent, tell: Tell<'_>) {
    match event {
        JobEvent::Progress { message, percent: None } => tell(&message),
        JobEvent::Progress { message, percent: Some(percent) } => tell(&format!("{message} ({percent:.0}%)")),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::working;
    use rbee_contract::{ErrorCode, JobError};
    use rbee_jobs::JobCtx;
    use serde_json::json;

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
