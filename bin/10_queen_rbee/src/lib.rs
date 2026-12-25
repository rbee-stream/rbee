//! queen-rbee: chooses a worker for each inference, and passes the other work on to the hives

mod http;
mod job_router;
mod machines;

pub use job_router::QueenState;
pub use machines::Machines;

use anyhow::Result;
use axum::{
    routing::{get, post},
    Router,
};
use clap::Parser;
use rbee_daemon::{Access, Settings, Source, QUEEN};
use rbee_jobs::Jobs;
use std::collections::HashMap;
use tokio_util::sync::CancellationToken;

shadow_rs::shadow!(build);

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The command line of queen-rbee
#[derive(Parser, Debug)]
#[command(name = "queen-rbee")]
#[command(about = "rbee Orchestrator Daemon - Job scheduling and hive management")]
#[command(version)]
pub struct Args {
    /// HTTP server port (can also be set via QUEEN_PORT env var)
    #[arg(short, long)]
    port: Option<u16>,

    /// Print build information and exit
    #[arg(long, hide = true)]
    build_info: bool,
}

/// Runs the queen until it is told to stop. `env` is the environment of the process.
pub async fn run(args: Args, env: HashMap<String, String>) -> Result<()> {
    if args.build_info {
        println!("{}", build::BUILD_RUST_CHANNEL);
        return Ok(());
    }
    let source = Source::read(&QUEEN, env.clone())?;
    rbee_daemon::log_to_stderr(&source)?;
    let settings = Settings::read(&QUEEN, &source, args.port)?;
    let machines = Machines::follow(move || rbee_daemon::machines::load(&Source::read(&QUEEN, env.clone())?))?;

    let (listener, _instance) = rbee_daemon::listen(&QUEEN, &source, &settings, VERSION).await?;
    let (jobs, stopping) = (Jobs::default(), CancellationToken::new());
    let app = app(&settings, QueenState::new(machines, stopping.clone()), jobs.clone());

    rbee_daemon::stop_on_signals(stopping.clone())?;
    tracing::info!("Listening on {}", rbee_daemon::local_url(settings.bind, listener.local_addr()?.port()));
    rbee_daemon::serve(listener, app, &jobs, async {}, stopping).await
}

#[derive(rust_embed::RustEmbed)]
#[folder = "ui/app/dist"]
struct Page;

/// All routes of the queen, behind its access rule
pub fn app(settings: &Settings, state: QueenState, jobs: Jobs) -> Router {
    // A queen gives no tokens to browsers.
    let access = Access::new(&QUEEN, settings, |_| false);
    let stopping = state.stopping.clone();
    let (starter, job_state) = (jobs.clone(), state.clone());
    let routes = Router::new()
        .route("/v1/state/stream", get(http::handle_state_stream))
        .route("/v1/models", get(http::handle_list_models))
        .route("/v1/chat/completions", post(http::handle_chat_completions))
        .with_state(state)
        .merge(rbee_jobs::routes(jobs, move |request| job_router::accept(&starter, &job_state, request)));
    rbee_daemon::app::<Page>(routes, access, VERSION, stopping)
}
