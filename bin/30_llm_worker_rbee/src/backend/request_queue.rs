//! The requests that wait for the generation engine

use crate::common::SamplingConfig;
use anyhow::{anyhow, bail, Context, Result};
use rbee_contract::Input;
use rbee_jobs::JobCtx;
use tokio::sync::{mpsc, oneshot};

/// One generation. It ends when the engine reports to `outcome`, or drops it.
pub struct GenerationRequest {
    /// Text to continue, or chat messages to render with the model's chat template
    pub input: Input,
    /// Sampling configuration (temperature, `top_p`, etc.)
    pub config: SamplingConfig,
    /// Takes the text and says when to stop
    pub ctx: JobCtx,
    turn: oneshot::Sender<()>,
    outcome: oneshot::Sender<Result<()>>,
}

impl GenerationRequest {
    /// Run `generate` as the outcome of this request, unless it was cancelled while it waited.
    pub fn answer(self, generate: impl FnOnce(Input, &SamplingConfig, &JobCtx) -> Result<()>) {
        if self.turn.send(()).is_ok() {
            let _ = self.outcome.send(generate(self.input, &self.config, &self.ctx));
        }
    }
}

/// Where requests wait for the engine, which answers one at a time
#[derive(Clone)]
pub struct RequestQueue {
    tx: mpsc::UnboundedSender<GenerationRequest>,
}

impl RequestQueue {
    /// The queue, and the end the engine reads
    pub fn new() -> (Self, mpsc::UnboundedReceiver<GenerationRequest>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self { tx }, rx)
    }

    /// Wait for the engine to generate this. Returns after the engine has let go of the request.
    pub async fn generate(&self, input: Input, config: SamplingConfig, ctx: JobCtx) -> Result<()> {
        let cancel = ctx.cancel.clone();
        let (turn, mut my_turn) = oneshot::channel();
        let (outcome, my_outcome) = oneshot::channel();
        let request = GenerationRequest { input, config, ctx, turn, outcome };
        self.tx.send(request).map_err(|_| anyhow!("The generation engine has stopped"))?;

        tokio::select! {
            _ = &mut my_turn => {}
            _ = cancel.cancelled() => {
                my_turn.close();
                if my_turn.try_recv().is_err() {
                    bail!("Cancelled before its turn");
                }
            }
        }
        my_outcome.await.context("The generation engine has stopped")?
    }
}
