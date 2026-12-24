//! Runs operations on queen-rbee, or on a hive when no queen is running
//!
//! Results and generated text go to stdout, everything meant for people to stderr.

use anyhow::Result;
use rbee_contract::{JobEvent, QueenRequest};
use rbee_jobs::{Cancel, JobClient, RemoteJob};
use std::future::Future;
use std::io::Write;
use std::time::Duration;

fn client(base_url: String, name: String, update: String) -> JobClient {
    let token = env_config::shared_token();
    JobClient { http: JobClient::http(), base_url, token, name, update, version: env!("CARGO_PKG_VERSION") }
}

/// Client for the queen at `queen_url`
pub fn queen_client(queen_url: &str) -> JobClient {
    client(queen_url.to_string(), "queen".to_string(), "rbee queen install".to_string())
}

/// Where to send a hive operation: the queen, which forwards it to the named hive
/// (local or remote, with the shared token), or the hive directly when no
/// queen is running.
pub async fn hive_operation_client(hive_id: &str) -> JobClient {
    let queen_url = crate::config::Config::load()
        .map(|c| c.queen_url())
        .unwrap_or_else(|_| "http://localhost:7833".to_string());
    let queen = queen_client(&queen_url);
    let queen_up = queen
        .http
        .get(format!("{queen_url}/health"))
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .is_ok_and(|r| r.status().is_success());
    if queen_up {
        queen
    } else {
        client(get_hive_url(hive_id), format!("hive '{hive_id}'"), format!("rbee hive install {hive_id}"))
    }
}

/// Helper to get hive URL from alias
///
/// Resolves hive alias to HTTP URL
///
/// # Behavior
/// - "localhost" → `http://localhost:7835`
/// - Other aliases → Parse `~/.ssh/config` for host entry, use hostname
///
/// # Example
/// ```rust,ignore
/// // Localhost
/// let url = get_hive_url("localhost");
/// // → "http://localhost:7835"
///
/// // Remote (from ~/.ssh/config)
/// let url = get_hive_url("workstation");
/// // → "http://192.168.1.100:7835"
/// ```
fn get_hive_url(alias: &str) -> String {
    use crate::ssh_resolver::resolve_ssh_config;
    
    if alias == "localhost" {
        return "http://localhost:7835".to_string();
    }
    
    // Resolve via SSH config
    match resolve_ssh_config(alias) {
        Ok(ssh) => format!("http://{}:7835", ssh.hostname),
        Err(_) => {
            // Fallback: assume alias is hostname
            format!("http://{}:7835", alias)
        }
    }
}

/// Run an operation to its end and print what comes back. Ctrl+C cancels it.
pub async fn run_job(client: &JobClient, request: QueenRequest) -> Result<()> {
    let job = client.start(&request).await?;
    let interrupt = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    follow(job, interrupt, &mut std::io::stdout(), &mut std::io::stderr()).await
}

async fn follow(
    mut job: RemoteJob,
    interrupt: impl Future<Output = ()>,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<()> {
    tokio::pin!(interrupt);
    let mut mid_line = false;
    let outcome = loop {
        let event = tokio::select! {
            event = job.next() => event,
            _ = &mut interrupt => break cancel(&mut job, err).await,
        };
        match event {
            Ok(Some(JobEvent::Token { text })) => {
                write!(out, "{text}")?;
                out.flush()?;
                mid_line = !text.ends_with('\n');
            }
            Ok(Some(JobEvent::Progress { message, percent: None })) => writeln!(err, "{message}")?,
            Ok(Some(JobEvent::Progress { message, percent: Some(percent) })) => {
                writeln!(err, "{message} ({percent:.0}%)")?
            }
            Ok(Some(JobEvent::Result { value })) if !value.is_null() => {
                if std::mem::take(&mut mid_line) {
                    writeln!(out)?;
                }
                writeln!(out, "{}", serde_json::to_string_pretty(&value)?)?;
            }
            Ok(Some(_)) => {}
            Ok(None) => break Ok(()),
            Err(error) => break Err(error.into()),
        }
    };
    if mid_line {
        writeln!(out)?;
    }
    outcome
}

/// Cancel the job and tell what the server answered
async fn cancel(job: &mut RemoteJob, err: &mut impl Write) -> Result<()> {
    writeln!(err, "\n🛑 Cancelling...")?;
    match job.cancel().await? {
        Cancel::Ended(JobEvent::Cancelled) => anyhow::bail!("Cancelled"),
        Cancel::Ended(JobEvent::Failed(error)) => Err(error.into()),
        Cancel::Ended(_) => {
            writeln!(err, "It was already done before the cancel.")?;
            Ok(())
        }
        Cancel::Cancelling => anyhow::bail!("The cancel was received, but the work has not stopped yet."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbee_contract::{ErrorCode, JobError};
    use rbee_jobs::{protocol_layer, routes, JobCtx, Jobs, Policy};
    use serde_json::{json, Value};

    /// What the keeper prints on stdout and stderr, and its outcome, for a job with this `work`
    async fn printed<F>(
        work: fn(JobCtx) -> F,
        interrupt: impl Future<Output = ()>,
    ) -> (String, String, Result<()>)
    where
        F: Future<Output = Result<Value>> + Send + 'static,
    {
        let jobs = Jobs::default();
        let starter = jobs.clone();
        let routes = routes(jobs, move |_: QueenRequest| starter.start(Policy::ToEnd, work));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = queen_client(&format!("http://{}", listener.local_addr().unwrap()));
        tokio::spawn(async move { axum::serve(listener, routes.layer(protocol_layer("test"))).await.unwrap() });

        let (mut out, mut err) = (Vec::new(), Vec::new());
        let job = client.start(&QueenRequest::Status).await.unwrap();
        let outcome = follow(job, interrupt, &mut out, &mut err).await;
        (String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap(), outcome)
    }

    #[tokio::test]
    async fn only_text_and_results_go_to_stdout() {
        let work = |ctx: JobCtx| async move {
            ctx.percent("Downloading", 49.6);
            ctx.token("Hello,");
            ctx.token(" world");
            Ok(json!({"id": 1}))
        };
        let (out, err, outcome) = printed(work, std::future::pending()).await;
        assert_eq!(out, "Hello, world\n{\n  \"id\": 1\n}\n");
        assert_eq!(err, "Downloading (50%)\n");
        outcome.unwrap();
    }

    #[tokio::test]
    async fn a_failed_job_is_an_error() {
        let work = |ctx: JobCtx| async move {
            ctx.token("partial");
            Err(JobError::new(ErrorCode::NotFound, "no such model").into())
        };
        let (out, _, outcome) = printed(work, std::future::pending()).await;
        assert_eq!(out, "partial\n");
        assert_eq!(outcome.unwrap_err().to_string(), "no such model");
    }

    #[tokio::test]
    async fn an_interrupt_cancels_the_job_and_tells_the_answer() {
        let work = |ctx: JobCtx| async move {
            ctx.cancel.cancelled().await;
            anyhow::bail!("stopped")
        };
        let (_, err, outcome) = printed(work, std::future::ready(())).await;
        assert!(err.contains("Cancelling"), "{err}");
        assert_eq!(outcome.unwrap_err().to_string(), "Cancelled");
    }

    #[tokio::test]
    async fn an_interrupt_that_comes_too_late_is_no_error() {
        // Finishes its work in spite of the cancel
        let work = |ctx: JobCtx| async move {
            ctx.cancel.cancelled().await;
            Ok(json!(null))
        };
        let (_, err, outcome) = printed(work, std::future::ready(())).await;
        assert!(err.contains("already done"), "{err}");
        outcome.unwrap();
    }
}
