//! Generation engine: runs queued requests one at a time on a blocking thread
//!
//! - Runs in `spawn_blocking` so model compute never blocks the async runtime
//! - Processes requests sequentially from the queue
//! - Sends tokens through each request's channel as they are generated
//! - Reports failures (including panics) to the client as `TokenResponse::Error`,
//!   and keeps serving later requests

use super::chat_template;
use super::generate::{self, Finish};
use super::inference::CandleInferenceBackend;
use super::request_queue::{GenerationRequest, TokenResponse};
use rbee_contract::Input;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

/// Pulls requests from the queue and generates their tokens
pub struct GenerationEngine {
    backend: Arc<Mutex<CandleInferenceBackend>>,
    request_rx: mpsc::UnboundedReceiver<GenerationRequest>,
}

impl GenerationEngine {
    /// Create an engine for `backend`, fed by `request_rx`
    pub fn new(
        backend: Arc<Mutex<CandleInferenceBackend>>,
        request_rx: mpsc::UnboundedReceiver<GenerationRequest>,
    ) -> Self {
        Self { backend, request_rx }
    }

    /// Start processing requests on a blocking thread
    pub fn start(mut self) {
        tokio::task::spawn_blocking(move || {
            let rt = tokio::runtime::Handle::current();
            tracing::info!("Generation engine started");

            while let Some(request) = rt.block_on(self.request_rx.recv()) {
                // A panic during an earlier request poisons the mutex; the model is still
                // usable because every request starts by resetting the KV cache.
                let mut backend = self.backend.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                run_request(&mut backend, request);
            }

            tracing::info!("Request channel closed, generation engine stopped");
        });
    }
}

/// Generate one request and report the outcome on its channel
fn run_request(backend: &mut CandleInferenceBackend, request: GenerationRequest) {
    let GenerationRequest { request_id, input, config, response_tx } = request;

    let outcome = catch_unwind(AssertUnwindSafe(|| -> anyhow::Result<Finish> {
        // A rendered chat template already contains the BOS token
        let (prompt, add_special_tokens) = match (input, &backend.chat_template) {
            (Input::Messages { messages }, Some(template)) => (template.render(&messages)?, false),
            (Input::Messages { messages }, None) => (chat_template::plain_transcript(&messages), true),
            (Input::Prompt { prompt }, _) => (prompt, true),
        };
        tracing::info!(
            request_id = %request_id,
            prompt_chars = prompt.len(),
            max_tokens = config.max_tokens,
            "Processing generation request"
        );
        generate::generate(backend, &prompt, add_special_tokens, &config, |text| {
            response_tx.send(TokenResponse::Token(text)).is_ok()
        })
    }));

    let error = match outcome {
        Ok(Ok(finish)) => {
            tracing::info!(request_id = %request_id, ?finish, "Generation finished");
            let _ = response_tx.send(TokenResponse::Done);
            return;
        }
        Ok(Err(e)) => format!("{e:#}"),
        Err(panic) => {
            let message = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".to_string());
            format!("generation panicked: {message}")
        }
    };
    tracing::error!(request_id = %request_id, error = %error, "Generation failed");
    let _ = response_tx.send(TokenResponse::Error(error));
}
