//! A daemon that does nothing, for the tests of its commands in tests/process.rs. TINY says how it behaves.

use rbee_daemon::{control, environment, exit, listen, serve, Command, Daemon, Settings, Source};
use std::collections::HashMap;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

static TINY: Daemon = Daemon {
    name: "tiny",
    program: "tiny_daemon",
    default_port: 0,
    port_var: "TINY_PORT",
    token_var: "TINY_TOKEN",
    token_file: None,
    settings: &[
        "TINY_PORT",
        "RBEE_BIND_ADDR",
        "TINY_TOKEN",
        "RBEE_ALLOWED_ORIGINS",
        "RBEE_TRUSTED_HOSTS",
        "TINY_EXTRA",
        "TINY_LIST",
        "RUST_LOG",
    ],
    read_again: &["TINY_LIST"],
    start_limit: Duration::from_secs(2),
    stop_limit: Duration::from_secs(1),
};

#[derive(clap::Parser)]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[tokio::main]
async fn main() {
    let version = std::env::var("TINY_VERSION").unwrap_or_else(|_| "1".into());
    exit(match <Args as clap::Parser>::parse().command {
        Command::Run(args) => run(args.port, environment(), &version).await,
        Command::Control(command) => control(command, &TINY, environment(), &version),
    })
}

async fn run(port: Option<u16>, env: HashMap<String, String>, version: &str) -> anyhow::Result<i32> {
    let how = env.get("TINY").cloned().unwrap_or_default();
    if how == "fails" {
        (1..=30).for_each(|line| eprintln!("line {line}"));
        return Ok(1);
    }
    let source = Source::read(&TINY, env)?;
    let settings = Settings::read(&TINY, &source, port)?;
    let listener = listen(&TINY, &source, &settings, version).await?;
    if how == "pauses" {
        std::future::pending::<()>().await;
    }
    let stopping = CancellationToken::new();
    // "deaf" gets the signal and does nothing with it.
    let told = if how == "deaf" { CancellationToken::new() } else { stopping.clone() };
    rbee_jobs::stop_on_signals(told)?;
    serve(listener, axum::Router::new(), &rbee_jobs::Jobs::default(), async {}, stopping).await?;
    Ok(0)
}
