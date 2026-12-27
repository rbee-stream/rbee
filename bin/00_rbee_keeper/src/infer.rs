//! An answer of a worker that the queen chooses

use anyhow::{Context, Result};
use rbee_contract::{InferReport, JobEvent, QueenRequest};
use rbee_jobs::JobClient;
use std::future::Future;
use std::io;
use tokio::sync::Notify;

use crate::queen;

/// Let the queen answer. `on_text` gets each piece of the answer, and `tell` what takes long before it. The work ends when `cancelled` completes, or when
/// `on_text` fails, which is an error.
pub(crate) async fn infer(
    request: QueenRequest,
    cancelled: impl Future<Output = ()>,
    on_text: impl FnMut(&str) -> io::Result<()>,
    tell: impl FnMut(&str),
) -> Result<InferReport> {
    infer_with(&queen::client()?, request, cancelled, on_text, tell).await
}

pub(crate) async fn infer_with(
    queen: &JobClient,
    request: QueenRequest,
    cancelled: impl Future<Output = ()>,
    mut on_text: impl FnMut(&str) -> io::Result<()>,
    mut tell: impl FnMut(&str),
) -> Result<InferReport> {
    let mut taken = Ok(());
    let refused = Notify::new();
    let on_event = |event| match event {
        // After a failure the rest has no use, until the work has stopped.
        JobEvent::Token { text } if taken.is_ok() => {
            taken = on_text(&text);
            if taken.is_err() {
                refused.notify_one();
            }
        }
        JobEvent::Progress { message, .. } => tell(&message),
        _ => {}
    };
    let ended = async {
        tokio::select! {
            () = cancelled => {}
            () = refused.notified() => {}
        }
    };
    let outcome = queen.start(&request).await?.finish_unless(ended, on_event).await;
    taken.context("Could not write the answer")?;
    Ok(outcome?)
}
