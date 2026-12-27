//! A worker with an engine that needs no model: it repeats the last message. Used by tools/e2e.sh and the tests of the
//! worker and the hive. The words in its model file say how the load goes or that it never answers, and some prompts how
//! the answer does.

use anyhow::{bail, Context, Result};
use llm_worker_rbee::engine::{Engine, Progress};
use llm_worker_rbee::sampling::SamplingConfig;
use rbee_contract::{Backend, Finish, InferReport, Input};
use rbee_jobs::JobCtx;
use std::time::{Duration, Instant};

struct Echo {
    device: usize,
    context: usize,
    /// It fails to give a first token
    fault: Option<Fault>,
}

#[derive(Clone, Copy)]
enum Fault {
    /// The worker crashes
    Mortal,
    /// It says nothing until it is cancelled
    Silent,
}

impl Engine for Echo {
    fn answer(&mut self, input: Input, _: &SamplingConfig, ctx: &JobCtx, progress: &Progress) -> Result<InferReport> {
        match self.fault {
            Some(Fault::Mortal) => std::process::abort(),
            Some(Fault::Silent) => {
                while !ctx.cancel.is_cancelled() {
                    std::thread::sleep(Duration::from_millis(10));
                }
                bail!("Cancelled")
            }
            None => {}
        }
        let text = match input {
            Input::Prompt { prompt } => prompt,
            Input::Messages { messages } => messages.last().map(|m| m.content.clone()).unwrap_or_default(),
        };
        let (count, pause) = match text.as_str() {
            "for a second" => (10, 100),
            "for three seconds" => (30, 100),
            "for ever" => (u32::MAX, 100),
            _ => (3, 0),
        };
        let text = match text.as_str() {
            "where" => self.place(),
            "context" => self.context.to_string(),
            _ => text,
        };
        let words = ["You", " said: ", &text];
        for index in 0..count {
            if ctx.cancel.is_cancelled() {
                bail!("Cancelled");
            }
            std::thread::sleep(Duration::from_millis(pause));
            ctx.token(*words.get(index as usize).unwrap_or(&"."));
            progress.mark();
            match text.as_str() {
                "too long" => bail!("DriverError(CUDA_ERROR_OUT_OF_MEMORY, \"out of memory\")"),
                "block" => block(),
                "die" => {
                    // Time for the token to reach the reader
                    std::thread::sleep(Duration::from_millis(300));
                    std::process::abort()
                }
                _ => {}
            }
        }
        Ok(InferReport { finish: Finish::Stop, prompt_tokens: 1, completion_tokens: count })
    }
}

impl Echo {
    /// Where it was told to compute
    fn place(&self) -> String {
        let var = |name| std::env::var(name).unwrap_or_default();
        format!("{} {} {}", self.device, var("CUDA_VISIBLE_DEVICES"), var("LD_LIBRARY_PATH"))
    }
}

fn block() -> ! {
    loop {
        std::thread::park();
    }
}

fn main() {
    llm_worker_rbee::run_with(Backend::Cpu, |args, progress| {
        let model = std::fs::read_to_string(&args.model).with_context(|| format!("no model file at {}", args.model.display()))?;
        let mut words = model.split_whitespace();
        let mut fault = None;
        while let Some(word) = words.next() {
            match word {
                "broken" => bail!("The model is broken"),
                "endless" => block(),
                "mortal" => fault = Some(Fault::Mortal),
                "silent" => fault = Some(Fault::Silent),
                // SAFETY: SIG_IGN runs no code of this process.
                "deaf" => unsafe {
                    libc::signal(libc::SIGTERM, libc::SIG_IGN);
                },
                // Reads for so many milliseconds
                "reading" => {
                    let time = Duration::from_millis(words.next().context("no time")?.parse()?);
                    let start = Instant::now();
                    while start.elapsed() < time {
                        std::thread::sleep(Duration::from_millis(10));
                        progress.mark();
                    }
                }
                // Takes a card that has room for one process. The file that is named after it has the one that is on it.
                "card" => {
                    let file = words.next().context("no file")?;
                    let holder = std::fs::read_to_string(file).ok().and_then(|pid| pid.parse().ok());
                    // SAFETY: signal 0 is not sent; it only tells whether the process is there.
                    if holder.is_some_and(|pid| unsafe { libc::kill(pid, 0) } == 0) {
                        bail!("DriverError(CUDA_ERROR_OUT_OF_MEMORY, \"out of memory\")");
                    }
                    std::fs::write(file, std::process::id().to_string())?;
                }
                other => bail!("The fake worker does not know '{other}'"),
            }
        }
        Ok(Echo { device: args.device, context: args.context, fault })
    })
}
