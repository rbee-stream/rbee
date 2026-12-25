//! rbee-hive: manages the models and the workers of one machine

mod devices;
mod job_router;
mod operations;
mod pairing;
mod pkgbuild_executor;
mod pkgbuild_parser;
mod source_fetcher;
mod state;
mod worker_install;
mod workers;

use anyhow::Result;
use axum::{routing::get, Json, Router};
use clap::Parser;
use job_router::HiveState;
use operations::worker::WorkerSettings;
use pairing::Pairing;
use rbee_contract::Capabilities;
use rbee_daemon::{Access, RunArgs, Settings, Source, HIVE};
use rbee_hive_model_catalog::ModelCatalog;
use rbee_hive_model_provisioner::ModelProvisioner;
use rbee_hive_worker_catalog::WorkerCatalog;
use rbee_jobs::Jobs;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use workers::Workers;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The command line of rbee-hive
#[derive(Parser, Debug)]
#[command(name = "rbee-hive")]
#[command(about = "rbee Hive Daemon - Worker and model management")]
#[command(version, args_conflicts_with_subcommands = true)]
pub struct Args {
    #[command(flatten)]
    run: RunArgs,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(clap::Subcommand, Debug)]
enum Command {
    #[command(flatten)]
    Daemon(rbee_daemon::Command),
    /// Let the hive listen for other machines from its next start on, and print its port, address and token as JSON.
    /// An address and a token that are set stay
    Share {
        /// Address to listen on, in place of the one that is set. Without either it is 0.0.0.0
        #[arg(long)]
        bind: Option<IpAddr>,
        /// Change nothing, only print
        #[arg(long, conflicts_with = "bind")]
        show: bool,
    },
}

/// Carries out the command line and returns the exit code. `env` is the environment of the process.
pub async fn main(args: Args, env: HashMap<String, String>) -> Result<i32> {
    match args.command {
        None => run(args.run, env).await?,
        Some(Command::Daemon(rbee_daemon::Command::Run(args))) => run(args, env).await?,
        Some(Command::Daemon(rbee_daemon::Command::Control(command))) => {
            return rbee_daemon::control(command, &HIVE, env, VERSION);
        }
        Some(Command::Share { bind, show }) => {
            let shared = if show { rbee_daemon::shared(env)? } else { rbee_daemon::share(env, bind)? };
            println!("{}", serde_json::to_string(&shared)?);
        }
    }
    Ok(0)
}

/// Runs the hive until it is told to stop.
async fn run(args: RunArgs, env: HashMap<String, String>) -> Result<()> {
    let source = Source::read(&HIVE, env)?;
    rbee_daemon::log_to_stderr(&source)?;
    let settings = Settings::read(&HIVE, &source, args.port)?;
    let worker_settings = Arc::new(WorkerSettings::read(&source));

    let listener = rbee_daemon::listen(&HIVE, &source, &settings, VERSION).await?;

    let (models, programs) = (Arc::new(ModelCatalog::new()?), Arc::new(WorkerCatalog::new()?));
    let workers = Workers::new(&source.state_dir, models.clone(), programs.clone(), worker_settings.clone())?;
    let hive = HiveState {
        model_catalog: models,
        model_provisioner: Arc::new(ModelProvisioner::new()?),
        worker_catalog: programs,
        settings: worker_settings,
        workers: workers.clone(),
    };
    let pairing = Arc::new(Pairing::load(source.config_dir.join("hive-tokens.json")));
    let (jobs, stopping) = (Jobs::default(), CancellationToken::new());
    let app = app(&settings, hive, pairing.clone(), jobs.clone(), stopping.clone());

    rbee_daemon::stop_on_signals(stopping.clone())?;
    pairing.announce_code();
    workers.restore(&jobs);
    rbee_daemon::serve(listener, app, &jobs, workers.shutdown(), stopping).await
}

#[derive(rust_embed::RustEmbed)]
#[folder = "ui/app/dist"]
struct Page;

/// All routes of the hive, behind its access rule
fn app(
    settings: &Settings,
    hive: HiveState,
    pairing: Arc<Pairing>,
    jobs: Jobs,
    stopping: CancellationToken,
) -> Router {
    let paired = pairing.clone();
    let access = Access::new(&HIVE, settings, move |token| paired.verify(token));
    let starter = jobs.clone();
    let workers = hive.workers.clone();
    let routes = Router::new()
        .route("/v1/capabilities", get(|| async move { Json(Capabilities { devices: workers.devices().await }) }))
        .merge(state::routes(hive.workers.clone(), stopping.clone()))
        .merge(rbee_jobs::routes(jobs, move |operation| job_router::accept(&starter, &hive, operation)))
        .merge(pairing::routes(pairing, access.clone()));
    rbee_daemon::app::<Page>(routes, access, VERSION)
}

#[cfg(test)]
mod tests;
