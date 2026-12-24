//! Start a daemon on this machine

use anyhow::{Context, Result};
use lifecycle_shared::n;
use rbee_daemon::{read, Daemon, State};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use timeout_enforcer::with_timeout;
use tokio::process::{Child, Command};

/// Configuration for starting a daemon on this machine
#[derive(Debug, Clone)]
pub struct StartConfig {
    /// The daemon to start
    pub daemon: &'static Daemon,

    /// Folder of the record that says where it runs
    pub state_dir: PathBuf,

    /// Its command line
    pub args: Vec<String>,
}

/// Start the daemon and return its process id once it listens. Fails as soon as the process ends.
#[with_timeout(secs = 120, label = "Start daemon")]
pub async fn start_daemon(start_config: StartConfig) -> Result<u32> {
    let StartConfig { daemon, state_dir, args } = start_config;
    let program = daemon.program;

    n!("start_begin", "🚀 Starting {} locally", program);

    // Step 1: Find binary on local machine (smart mode-aware selection)
    n!("find_binary", "🔍 Locating {} binary locally...", program);

    // Phase 3 - Use smart check_binary_exists (prefers production, falls back to dev)
    use crate::utils::{check_binary_exists, CheckMode};
    if !check_binary_exists(program, CheckMode::Any).await {
        anyhow::bail!("Binary '{}' not found locally. Install it first with install_daemon()", program);
    }

    // Binary exists, now resolve its path
    use lifecycle_shared::BINARY_INSTALL_DIR;
    let binary_path = if let Ok(home) = std::env::var("HOME") {
        let installed_path = PathBuf::from(&home).join(BINARY_INSTALL_DIR).join(program);
        if installed_path.exists() {
            installed_path
        } else {
            PathBuf::from(format!("target/debug/{}", program))
        }
    } else {
        PathBuf::from(format!("target/debug/{}", program))
    };

    // Step 2: Start daemon in background
    n!("starting", "▶️  Starting daemon in background...");

    if !args.is_empty() {
        n!("start_with_args", "⚙️  Starting with args: {}", args.join(" "));
    }

    // nohup becomes the daemon, so the process id is that of the daemon.
    let mut process = Command::new("nohup")
        .arg(&binary_path)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Ctrl-C in this terminal is not for the daemon.
        .process_group(0)
        .spawn()
        .context("Failed to start daemon")?;
    let pid = wait_until_it_listens(&mut process, daemon, &state_dir).await?;

    n!("start_complete", "🎉 {} started successfully (PID: {})", program, pid);

    Ok(pid)
}

async fn wait_until_it_listens(process: &mut Child, daemon: &Daemon, state_dir: &std::path::Path) -> Result<u32> {
    loop {
        if let Some(status) = process.try_wait()? {
            let program = daemon.program;
            anyhow::bail!("{program} ended right after its start ({status}). Run {program} itself to see why");
        }
        if let State::Running { pid, .. } = read(state_dir, daemon)? {
            if process.id() == u32::try_from(pid).ok() {
                return Ok(pid.unsigned_abs());
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
