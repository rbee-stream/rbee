//! Stop a daemon on this machine: ask it over HTTP, and signal it when that does not work

use crate::shutdown::{shutdown_daemon, ShutdownConfig};
use anyhow::{Context, Result};
use lifecycle_shared::n;
use rbee_daemon::{read, Daemon, State};
use timeout_enforcer::with_timeout;

use std::path::{Path, PathBuf};
use std::time::Duration;

/// A daemon lets its jobs end (10 s) and its callers read that (5 s) before it exits.
const STOP_LIMIT: Duration = Duration::from_secs(18);

/// Configuration for stopping a daemon on this machine
#[derive(Debug, Clone)]
pub struct StopConfig {
    /// The daemon to stop
    pub daemon: &'static Daemon,

    /// Folder of the record that says where it runs
    pub state_dir: PathBuf,
}

/// Stop the daemon. Returns when its process has ended, also when it did not run.
#[with_timeout(secs = 40, label = "Stop daemon")]
pub async fn stop_daemon(stop_config: StopConfig) -> Result<()> {
    let StopConfig { daemon, state_dir } = stop_config;
    let program = daemon.program;
    let State::Running { record, .. } = read(&state_dir, daemon)? else {
        n!("stop_complete", "{} does not run", program);
        return Ok(());
    };
    let url = record.url();
    n!("stop_start", "🛑 Stopping {} at {}", program, url);

    let client = reqwest::Client::builder().timeout(Duration::from_secs(10)).build()?;
    let mut request = client.post(format!("{url}/v1/shutdown"));
    if let Some(token) = record.token {
        request = request.bearer_auth(token);
    }
    let problem = match request.send().await.and_then(|answer| answer.error_for_status()) {
        Ok(_) if wait_until_stopped(&state_dir, daemon).await? => {
            n!("stop_complete", "🎉 {} stopped successfully", program);
            return Ok(());
        }
        Ok(_) => "It still runs".to_string(),
        Err(error) => error.to_string(),
    };

    n!("stop_fallback", "⚠️  {}. Sending a signal instead", problem);
    let config = ShutdownConfig { daemon_name: program.to_string(), health_url: format!("{url}/health") };
    shutdown_daemon(config).await.context("Local shutdown failed")?;
    n!("stop_complete", "🎉 {} stopped successfully", program);
    Ok(())
}

async fn wait_until_stopped(state_dir: &Path, daemon: &Daemon) -> Result<bool> {
    let stopped = async {
        while !matches!(read(state_dir, daemon)?, State::Stopped) {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        anyhow::Ok(())
    };
    match tokio::time::timeout(STOP_LIMIT, stopped).await {
        Ok(result) => result.map(|()| true),
        Err(_) => Ok(false),
    }
}
