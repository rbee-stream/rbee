//! queen-rbee: chooses a worker for each inference

mod http;
mod inference;
mod job_router;
mod machines;
mod placement;

pub use inference::QueenState;
pub use machines::Machines;

use anyhow::Result;
use axum::{
    routing::{get, post},
    Router,
};
use clap::Parser;
use rbee_daemon::{Access, Command, RunArgs, Settings, Source, QUEEN};
use rbee_jobs::Jobs;
use std::collections::HashMap;
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;

/// The command line of queen-rbee
#[derive(Parser, Debug)]
#[command(name = "queen-rbee")]
#[command(about = "rbee queen: chooses a worker for each inference, and offers the OpenAI API")]
#[command(version, args_conflicts_with_subcommands = true)]
pub struct Args {
    #[command(flatten)]
    run: RunArgs,
    #[command(subcommand)]
    command: Option<Command>,
}

/// Carries out the command line and returns the exit code. `env` is the environment of the process.
pub async fn main(args: Args, env: HashMap<String, String>) -> Result<i32> {
    match args.command {
        None => run(args.run, env).await?,
        Some(Command::Run(args)) => run(args, env).await?,
        Some(Command::Control(command)) => return rbee_daemon::control(command, &QUEEN, env),
    }
    Ok(0)
}

/// Runs the queen until it is told to stop.
async fn run(args: RunArgs, env: HashMap<String, String>) -> Result<()> {
    let source = Source::read(&QUEEN, env.clone())?;
    let filter = source.parse("RUST_LOG")?.unwrap_or_else(|| EnvFilter::new("info"));
    // It logs each call, an error for each client that goes away, and with `trace` what is asked.
    rbee_jobs::log_to_stderr(Some(filter.add_directive("rmcp=off".parse()?)));
    let settings = Settings::read(&QUEEN, &source, args.port)?;
    let machines = Machines::follow(move || rbee_daemon::machines::load(&Source::read(&QUEEN, env.clone())?))?;

    let listener = rbee_daemon::listen(&QUEEN, &source, &settings).await?;
    let (jobs, stopping) = (Jobs::default(), CancellationToken::new());
    let app = app(&settings, QueenState::new(machines, stopping.clone()), jobs.clone());

    rbee_jobs::stop_on_signals(stopping.clone())?;
    rbee_daemon::serve(listener, app, &jobs, async {}, stopping).await
}

#[derive(rust_embed::RustEmbed)]
#[folder = "ui/app/dist"]
struct Page;

/// All routes of the queen, behind its access rule
pub fn app(settings: &Settings, state: QueenState, jobs: Jobs) -> Router {
    let access = Access::new(&QUEEN, settings, None);
    let (starter, job_state) = (jobs.clone(), state.clone());
    let mcp = http::mcp_server(access.clone(), state.clone(), jobs.clone());
    let routes = Router::new()
        .route("/v1/state/stream", get(http::handle_state_stream))
        .route("/v1/models", get(http::handle_list_models))
        .route("/v1/chat/completions", post(http::handle_chat_completions))
        .with_state(state)
        .route("/v1/mcp", mcp)
        .merge(rbee_jobs::routes(jobs, move |request| job_router::accept(&starter, &job_state, request)));
    rbee_daemon::app::<Page>(routes, access)
}
