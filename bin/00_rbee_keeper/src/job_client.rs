//! Runs operations on queen-rbee, or on a hive when no queen is running
//!
//! Results and generated text go to stdout, everything meant for people to stderr. The result of an inference only
//! tells how its text ended, so it goes to stderr too.

use anyhow::Result;
use rbee_contract::{JobEvent, QueenRequest};
use rbee_daemon::{machines, Address, QUEEN};
use rbee_jobs::{Cancel, JobClient, RemoteJob};
use std::future::Future;
use std::io::Write;

use crate::daemons::{local_address, queen_settings};

fn client(Address { url, token }: Address, name: String, update: String) -> JobClient {
    let version = env!("CARGO_PKG_VERSION");
    JobClient { http: JobClient::http(), base_url: url, token, name, update, version }
}

/// Client for the queen of this machine. An error when it does not run.
pub fn queen_client() -> Result<JobClient> {
    Ok(client(local_address(&QUEEN)?, "queen".to_string(), "rbee queen install".to_string()))
}

/// Where to send a hive operation: the queen, which forwards it to the hive of the named machine, or that hive itself
/// when no queen is running.
pub fn hive_operation_client(hive_id: &str) -> Result<JobClient> {
    if let Ok(queen) = queen_client() {
        return Ok(queen);
    }
    let address = machines::find(machines::load(&queen_settings()?)?, hive_id)?.address()?;
    Ok(client(address, format!("hive '{hive_id}'"), format!("rbee hive install {hive_id}")))
}

/// Run an operation to its end and print what comes back. Ctrl+C cancels it.
pub async fn run_job(client: &JobClient, request: QueenRequest) -> Result<()> {
    let gives_text = matches!(request, QueenRequest::Infer { .. });
    let job = client.start(&request).await?;
    let interrupt = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    follow(job, gives_text, interrupt, &mut std::io::stdout(), &mut std::io::stderr()).await
}

async fn follow(
    mut job: RemoteJob,
    gives_text: bool,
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
                let result: &mut dyn Write = if gives_text { &mut *err } else { &mut *out };
                writeln!(result, "{}", serde_json::to_string_pretty(&value)?)?;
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
pub(crate) mod tests {
    use super::*;
    use rbee_contract::{ErrorCode, JobError};
    use rbee_jobs::{protocol_layer, routes, JobCtx, Jobs, Policy};
    use serde_json::{json, Value};

    /// Client for a queen with these routes
    pub(crate) async fn serve(routes: axum::Router) -> JobClient {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, routes.layer(protocol_layer("test"))).await.unwrap() });
        client(Address { url, token: None }, "queen".into(), "".into())
    }

    /// An operation that gives no text
    fn list() -> QueenRequest {
        QueenRequest::Hive { hive_id: "localhost".into(), operation: rbee_contract::HiveOperation::ModelList }
    }

    /// What the keeper prints on stdout and stderr, and its outcome, for a job with this `work`
    async fn printed<F>(
        request: QueenRequest,
        work: fn(JobCtx) -> F,
        interrupt: impl Future<Output = ()>,
    ) -> (String, String, Result<()>)
    where
        F: Future<Output = Result<Value>> + Send + 'static,
    {
        let jobs = Jobs::default();
        let starter = jobs.clone();
        let routes = routes(jobs, move |_: QueenRequest| starter.start(Policy::ToEnd, work));
        let client = serve(routes).await;

        let (mut out, mut err) = (Vec::new(), Vec::new());
        let gives_text = matches!(request, QueenRequest::Infer { .. });
        let job = client.start(&request).await.unwrap();
        let outcome = follow(job, gives_text, interrupt, &mut out, &mut err).await;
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
        let (out, err, outcome) = printed(list(), work, std::future::pending()).await;
        assert_eq!(out, "Hello, world\n{\n  \"id\": 1\n}\n");
        assert_eq!(err, "Downloading (50%)\n");
        outcome.unwrap();
    }

    #[tokio::test]
    async fn an_answer_is_only_its_text_on_stdout() {
        let request = json!({"operation": "infer", "model": "m", "prompt": "p"});
        let work = |ctx: JobCtx| async move {
            ctx.token("Hello");
            Ok(json!({"finish": "length"}))
        };
        let (out, err, _) = printed(serde_json::from_value(request).unwrap(), work, std::future::pending()).await;
        assert_eq!(out, "Hello\n");
        assert!(err.contains("length"), "{err}");
    }

    #[tokio::test]
    async fn a_failed_job_is_an_error() {
        let work = |ctx: JobCtx| async move {
            ctx.token("partial");
            Err(JobError::new(ErrorCode::NotFound, "no such model").into())
        };
        let (out, _, outcome) = printed(list(), work, std::future::pending()).await;
        assert_eq!(out, "partial\n");
        assert_eq!(outcome.unwrap_err().to_string(), "no such model");
    }

    #[tokio::test]
    async fn an_interrupt_cancels_the_job_and_tells_the_answer() {
        let work = |ctx: JobCtx| async move {
            ctx.cancel.cancelled().await;
            anyhow::bail!("stopped")
        };
        let (_, err, outcome) = printed(list(), work, std::future::ready(())).await;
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
        let (_, err, outcome) = printed(list(), work, std::future::ready(())).await;
        assert!(err.contains("already done"), "{err}");
        outcome.unwrap();
    }
}
