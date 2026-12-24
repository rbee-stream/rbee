//! A worker with an engine that needs no model: it repeats the last message. Used by tools/e2e.sh and
//! tests/program.rs. The text of its model file says how the load goes, and some prompts how the answer does.

use anyhow::{bail, Context, Result};
use llm_worker_rbee::common::SamplingConfig;
use llm_worker_rbee::engine::{Engine, Progress};
use rbee_contract::{Backend, Finish, InferReport, Input};
use rbee_jobs::JobCtx;
use std::time::Duration;

struct Echo;

impl Engine for Echo {
    fn answer(&mut self, input: Input, _: &SamplingConfig, ctx: &JobCtx, progress: &Progress) -> Result<InferReport> {
        let text = match input {
            Input::Prompt { prompt } => prompt,
            Input::Messages { messages } => messages.last().map(|m| m.content.clone()).unwrap_or_default(),
        };
        let (count, pause) = match text.as_str() {
            "for a second" => (10, 100),
            "for ever" => (u32::MAX, 100),
            _ => (3, 0),
        };
        let words = ["You", " said: ", &text];
        for index in 0..count {
            if ctx.cancel.is_cancelled() {
                bail!("Cancelled");
            }
            std::thread::sleep(Duration::from_millis(pause));
            ctx.token(*words.get(index as usize).unwrap_or(&"."));
            progress.mark();
        }
        Ok(InferReport { finish: Finish::Stop, prompt_tokens: 1, completion_tokens: count })
    }
}

fn main() {
    llm_worker_rbee::run_with(Backend::Cpu, |args, _| {
        let model = std::fs::read_to_string(&args.model).with_context(|| format!("no model file at {}", args.model))?;
        match model.trim() {
            "broken" => bail!("The model is broken"),
            "endless" => loop {
                std::thread::park();
            },
            _ => Ok(Echo),
        }
    })
}
