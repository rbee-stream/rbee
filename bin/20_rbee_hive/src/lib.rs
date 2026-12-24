//! rbee-hive: manages the models and the workers of one machine

mod devices;
mod heartbeat;
mod job_router;
mod operations;
mod pairing;
mod pkgbuild_executor;
mod pkgbuild_parser;
mod source_fetcher;
mod telemetry;
mod worker_install;

use anyhow::Result;
use axum::{routing::get, Json, Router};
use clap::Parser;
use job_router::HiveState;
use operations::worker::WorkerSettings;
use pairing::Pairing;
use port_assigner::PortAssigner;
use rbee_contract::{Capabilities, HealthStatus, HiveEvent, HiveInfo, OperationalStatus};
use rbee_daemon::{Access, Settings, Source, HIVE};
use rbee_hive_model_catalog::ModelCatalog;
use rbee_hive_model_provisioner::ModelProvisioner;
use rbee_hive_worker_catalog::WorkerCatalog;
use rbee_jobs::Jobs;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

shadow_rs::shadow!(build);

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The command line of rbee-hive
#[derive(Parser, Debug)]
#[command(name = "rbee-hive")]
#[command(about = "rbee Hive Daemon - Worker and model management")]
#[command(version)]
pub struct Args {
    /// HTTP server port (can also be set via HIVE_PORT env var)
    #[arg(short, long)]
    port: Option<u16>,

    /// Hive ID/alias (can also be set via HIVE_ID env var)
    #[arg(long)]
    hive_id: Option<String>,

    /// Print build information and exit
    #[arg(long, hide = true)]
    build_info: bool,
}

/// Runs the hive until it is told to stop. `env` is the environment of the process.
pub async fn run(args: Args, env: HashMap<String, String>) -> Result<()> {
    if args.build_info {
        println!("{}", build::BUILD_RUST_CHANNEL);
        return Ok(());
    }
    let source = Source::read(&HIVE, env)?;
    rbee_daemon::log_to_stderr(&source)?;
    let settings = Settings::read(&HIVE, &source, args.port)?;
    let workers = WorkerSettings::read(&source, &settings)?;
    let id = args.hive_id.or(source.get("HIVE_ID").map(str::to_string)).unwrap_or_else(|| "localhost".into());

    let (listener, _instance) = rbee_daemon::listen(&HIVE, &source, &settings, VERSION).await?;
    let port = listener.local_addr()?.port();
    let url = rbee_daemon::local_url(settings.bind, port);

    let hive = HiveState {
        model_catalog: Arc::new(ModelCatalog::new()?),
        model_provisioner: Arc::new(ModelProvisioner::new()?),
        worker_catalog: Arc::new(WorkerCatalog::new()?),
        port_assigner: PortAssigner::new(),
        workers: Arc::new(workers),
    };
    let pairing = Arc::new(Pairing::load(id.clone(), source.config_dir.join("hive-tokens.json")));
    let events = telemetry::start(HiveInfo {
        id: id.clone(),
        hostname: "127.0.0.1".to_string(),
        port,
        operational_status: OperationalStatus::Ready,
        health_status: HealthStatus::Healthy,
        version: VERSION.to_string(),
    });
    let (jobs, stopping) = (Jobs::default(), CancellationToken::new());
    let app = app(&settings, hive, pairing.clone(), events, jobs.clone(), stopping.clone());

    rbee_daemon::stop_on_signals(stopping.clone())?;
    tracing::info!("Listening on {url}");
    pairing.announce_code();
    tokio::spawn(heartbeat::announce(id, url, source.state_dir));
    rbee_daemon::serve(listener, app, &jobs, stopping).await
}

#[derive(rust_embed::RustEmbed)]
#[folder = "ui/app/dist"]
struct Page;

/// All routes of the hive, behind its access rule
fn app(
    settings: &Settings,
    hive: HiveState,
    pairing: Arc<Pairing>,
    events: broadcast::Sender<HiveEvent>,
    jobs: Jobs,
    stopping: CancellationToken,
) -> Router {
    let paired = pairing.clone();
    let access = Access::new(&HIVE, settings, move |token| paired.verify(token));
    let starter = jobs.clone();
    let routes = Router::new()
        .route("/v1/capabilities", get(|| async { Json(Capabilities { devices: devices::detect() }) }))
        .merge(telemetry::routes(events, stopping.clone()))
        .merge(rbee_jobs::routes(jobs, move |operation| job_router::accept(&starter, &hive, operation)))
        .merge(pairing::routes(pairing, access.clone()));
    rbee_daemon::app::<Page>(routes, access, VERSION, stopping)
}

#[cfg(test)]
mod tests;
