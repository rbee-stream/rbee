//! queen-rbee: chooses a worker for each inference, and passes the other work on to the hives

mod discovery;
mod hive_forwarder;
mod hive_subscriber;
mod http;
mod job_router;

pub use hive_subscriber::start_hive_subscription;
pub use job_router::QueenState;

use anyhow::Result;
use axum::{
    routing::{get, post},
    Router,
};
use clap::Parser;
use queen_rbee_telemetry_registry::TelemetryRegistry;
use rbee_daemon::{Access, Peers, Settings, Source, HIVE, QUEEN};
use rbee_jobs::Jobs;
use std::collections::HashMap;
use std::sync::Arc;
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
    let source = Source::read(&QUEEN, env)?;
    rbee_daemon::log_to_stderr(&source)?;
    let settings = Settings::read(&QUEEN, &source, args.port)?;
    let remote_hives = discovery::configured_hives(&source)?;

    let (listener, _instance) = rbee_daemon::listen(&QUEEN, &source, &settings, VERSION).await?;
    let hives = Peers {
        remote: source.get("RBEE_TOKEN").map(str::to_string),
        state_dir: source.state_dir,
        daemon: &HIVE,
    };
    let (jobs, stopping) = (Jobs::default(), CancellationToken::new());
    let state = QueenState::new(Arc::new(TelemetryRegistry::new()), hives, stopping.clone());
    for (name, url) in remote_hives {
        state.follow_hive(name, url);
    }
    let app = app(&settings, state, jobs.clone());

    rbee_daemon::stop_on_signals(stopping.clone())?;
    tracing::info!("Listening on {}", rbee_daemon::local_url(settings.bind, listener.local_addr()?.port()));
    rbee_daemon::serve(listener, app, &jobs, stopping).await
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
        .route("/v1/hive/ready", post(http::handle_hive_ready))
        .route("/v1/heartbeats/stream", get(http::handle_heartbeat_stream))
        .route("/v1/models", get(http::handle_list_models))
        .route("/v1/chat/completions", post(http::handle_chat_completions))
        .with_state(state)
        .merge(rbee_jobs::routes(jobs, move |request| job_router::accept(&starter, &job_state, request)));
    rbee_daemon::app::<Page>(routes, access, VERSION, stopping)
}
