//! The start and the end of a worker, the same for every backend

use crate::backend::model::DEFAULT_CONTEXT;
use crate::backend::CandleInferenceBackend;
use crate::engine::{self, Engine, Progress, Queue};
use crate::http::{routes, Worker};
use anyhow::{anyhow, Context, Result};
use clap::builder::RangedU64ValueParser;
use clap::Parser;
use rbee_contract::{worker_version, Backend, EXIT_PORT_TAKEN};
use rbee_jobs::Jobs;
use std::future::IntoFuture;
use std::io::{ErrorKind, IsTerminal, Write};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::signal::unix::{signal, SignalKind};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;

/// How long a stop lets the running answer go on
const LAST_ANSWER: Duration = Duration::from_secs(10);
/// How long a stop waits for callers to take the end of their answer
const DRAIN: Duration = Duration::from_secs(5);

/// Loads one model and answers for it over HTTP. A hive starts it.
#[derive(Parser, Debug)]
#[command(version = version())]
pub struct Args {
    /// Model file (.gguf)
    #[arg(long)]
    pub model: PathBuf,

    /// Id of the model, which requests must ask for: org/repo:file.gguf
    #[arg(long)]
    pub model_id: String,

    /// Port to listen on, at 127.0.0.1
    #[arg(long)]
    pub port: u16,

    /// Number of the device to compute on
    #[arg(long, default_value_t = 0)]
    pub device: usize,

    /// Most tokens of a prompt and its answer together. A model that was made for fewer gets those
    #[arg(long, default_value_t = DEFAULT_CONTEXT, value_parser = RangedU64ValueParser::<usize>::new().range(2..))]
    pub context: usize,

    /// Stop at once when stdin closes, as it does when the program that started this worker is gone
    #[arg(long)]
    pub stop_with_parent: bool,
}

fn version() -> &'static str {
    worker_version(env!("CARGO_PKG_VERSION")).leak()
}

/// The whole program of a worker for `backend`
pub fn run(backend: Backend) -> ! {
    run_with(backend, move |args, progress| {
        CandleInferenceBackend::load(&args.model, backend, args.device, args.context, progress)
    })
}

/// [`run`] with the engine that `load` gives
pub fn run_with<E: Engine>(
    backend: Backend,
    load: impl FnOnce(&Args, &Progress) -> Result<E> + Send + 'static,
) -> ! {
    match start(Args::parse(), backend, load) {
        Ok(()) => leave(0),
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "Error: {error:#}");
            let port_taken =
                error.downcast_ref::<std::io::Error>().is_some_and(|error| error.kind() == ErrorKind::AddrInUse);
            leave(if port_taken { EXIT_PORT_TAKEN } else { 1 })
        }
    }
}

/// Ends the process without waiting for the engine thread, which may be in the middle of something.
fn leave(code: i32) -> ! {
    // SAFETY: _exit takes any number and runs nothing of this process any more.
    unsafe { libc::_exit(code) }
}

fn start<E: Engine>(
    args: Args,
    backend: Backend,
    load: impl FnOnce(&Args, &Progress) -> Result<E> + Send + 'static,
) -> Result<()> {
    log_to_stderr()?;
    if args.stop_with_parent {
        // Nobody can receive an answer any more, and the memory must be free for the next hive.
        std::thread::spawn(|| {
            let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
            leave(0)
        });
    }
    let token = std::env::var("RBEE_WORKER_TOKEN").unwrap_or_default();
    if token.is_empty() {
        tracing::info!("No RBEE_WORKER_TOKEN set: requests are not authenticated");
    }
    tracing::debug!(?args, "Starting");

    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    runtime.block_on(async {
        let stopping = CancellationToken::new();
        stop_on_signals(stopping.clone())?;
        let address = (Ipv4Addr::LOCALHOST, args.port);
        let listener = TcpListener::bind(address)
            .await
            .with_context(|| format!("Could not listen on {}:{}", address.0, address.1))?;
        tracing::info!("Listening on port {}, loading {} on {backend} {}", args.port, args.model.display(), args.device);
        let model = args.model_id.clone();
        serve(listener, model, token, move |progress| load(&args, progress), stopping).await
    })
}

/// Writes the log to stderr. `RUST_LOG` chooses what.
fn log_to_stderr() -> Result<()> {
    let filter = std::env::var("RUST_LOG").ok().filter(|filter| !filter.trim().is_empty());
    let filter = EnvFilter::try_new(filter.as_deref().unwrap_or("info")).context("RUST_LOG is not a log filter")?;
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .with_env_filter(filter)
        // It reports a failed write with eprintln!, which panics when stderr is a file on a full disk.
        .log_internal_errors(false)
        .init();
    Ok(())
}

/// Fires `stopping` at SIGTERM and Ctrl-C.
fn stop_on_signals(stopping: CancellationToken) -> Result<()> {
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    tokio::spawn(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
        stopping.cancel();
    });
    Ok(())
}

/// Answers on `listener` for `model` with the engine that `load` gives, from now on, so also while it loads. Returns
/// after `stopping` fired and the running answer has ended, or with the reason when the engine failed.
pub async fn serve<E: Engine>(
    listener: TcpListener,
    model: String,
    token: String,
    load: impl FnOnce(&Progress) -> Result<E> + Send + 'static,
    stopping: CancellationToken,
) -> Result<()> {
    let progress = Progress::default();
    let (queue, requests) = Queue::new(stopping.clone());
    let mut failure = engine::start(load, progress.clone(), requests)?;

    let jobs = Jobs::default();
    let worker =
        Worker { model, progress: progress.clone(), queue, jobs: jobs.clone(), stopping: stopping.clone() };
    // Callers can cancel, read their answer and get a reason for a refusal until the last answer has ended.
    let close = CancellationToken::new();
    let server = axum::serve(listener, routes(worker, token)).with_graceful_shutdown(close.clone().cancelled_owned());
    let mut server = tokio::spawn(server.into_future());
    tokio::select! {
        ended = &mut server => return Ok(ended??),
        error = &mut failure => return Err(error.unwrap_or_else(|_| anyhow!("The engine thread crashed"))),
        _ = stopping.cancelled() => tracing::info!("Stopping"),
    }
    if progress.is_loading() {
        return Ok(());
    }
    let _ = timeout(LAST_ANSWER, progress.until_free()).await;
    jobs.shutdown().await;
    close.cancel();
    match timeout(DRAIN, &mut server).await {
        Ok(ended) => Ok(ended??),
        Err(_) => {
            tracing::warn!("Some callers did not take their answer in time");
            Ok(())
        }
    }
}
