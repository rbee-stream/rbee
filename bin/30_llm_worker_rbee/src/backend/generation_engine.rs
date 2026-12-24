//! Generation engine: runs queued requests one at a time on a blocking thread
//!
//! - Runs in `spawn_blocking` so model compute never blocks the async runtime
//! - Processes requests sequentially from the queue
//! - Gives tokens to each request's job as they are generated
//! - Reports failures (including panics) to the job, and keeps serving later requests

use super::chat_template;
use super::generate::{self, Finish};
use super::inference::CandleInferenceBackend;
use super::request_queue::GenerationRequest;
use crate::common::SamplingConfig;
use rbee_contract::Input;
use rbee_jobs::JobCtx;
use std::panic::{catch_unwind, AssertUnwindSafe};
use tokio::sync::mpsc;

/// Pulls requests from the queue and generates their tokens
pub struct GenerationEngine {
    backend: CandleInferenceBackend,
    request_rx: mpsc::UnboundedReceiver<GenerationRequest>,
}

impl GenerationEngine {
    /// Create an engine for `backend`, fed by `request_rx`
    pub fn new(backend: CandleInferenceBackend, request_rx: mpsc::UnboundedReceiver<GenerationRequest>) -> Self {
        Self { backend, request_rx }
    }

    /// Start processing requests on a blocking thread
    pub fn start(mut self) {
        tokio::task::spawn_blocking(move || {
            tracing::info!("Generation engine started");
            while let Some(request) = self.request_rx.blocking_recv() {
                request.answer(|input, config, ctx| {
                    // The model is still usable after a panic: every request starts by resetting the KV cache.
                    let outcome = catch_unwind(AssertUnwindSafe(|| run_request(&mut self.backend, input, config, ctx)));
                    let outcome = outcome.unwrap_or_else(|panic| {
                        let text = panic.downcast_ref::<String>().map(String::as_str);
                        let text = text.or(panic.downcast_ref::<&str>().copied()).unwrap_or("unknown panic");
                        Err(anyhow::anyhow!("generation panicked: {text}"))
                    });
                    match &outcome {
                        Err(error) if !ctx.cancel.is_cancelled() => tracing::error!("Generation failed: {error:#}"),
                        _ => {}
                    }
                    outcome
                });
            }
            tracing::info!("Request channel closed, generation engine stopped");
        });
    }
}

fn run_request(
    backend: &mut CandleInferenceBackend,
    input: Input,
    config: &SamplingConfig,
    ctx: &JobCtx,
) -> anyhow::Result<()> {
    // A rendered chat template already contains the BOS token
    let (prompt, add_special_tokens) = match (input, &backend.chat_template) {
        (Input::Messages { messages }, Some(template)) => (template.render(&messages)?, false),
        (Input::Messages { messages }, None) => (chat_template::plain_transcript(&messages), true),
        (Input::Prompt { prompt }, _) => (prompt, true),
    };
    tracing::info!(prompt_chars = prompt.len(), max_tokens = config.max_tokens, "Processing generation request");
    let finish = generate::generate(backend, &prompt, add_special_tokens, config, &ctx.cancel, |text| ctx.token(text))?;
    tracing::info!(?finish, "Generation finished");
    anyhow::ensure!(finish != Finish::Cancelled, "Cancelled");
    Ok(())
}
