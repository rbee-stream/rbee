//! The commands that install, start and stop the queen, which always runs on this machine

use anyhow::Result;
use clap::Subcommand;
use lifecycle_local::{install_daemon, InstallConfig};
use rbee_daemon::QUEEN;

use crate::daemons::{local_status, rebuild_local, start_local, stop_local, uninstall_local};

#[derive(Subcommand)]
pub enum QueenAction {
    /// Start queen-rbee daemon
    Start,
    /// Stop queen-rbee daemon
    Stop,
    /// Check queen-rbee daemon status
    Status,
    /// Rebuild queen from source
    Rebuild,
    /// Install queen binary
    /// Similar to hive install
    Install {
        /// Binary path (optional, auto-detect from target/)
        #[arg(short, long)]
        binary: Option<String>,
    },
    /// Uninstall queen binary
    /// Similar to hive uninstall
    Uninstall,
}

pub async fn handle_queen(action: QueenAction) -> Result<()> {
    match action {
        QueenAction::Start => start_local(&QUEEN, None).await,
        QueenAction::Stop => stop_local(&QUEEN).await,
        QueenAction::Status => {
            if local_status(&QUEEN).await?.is_running {
                tracing::info!("✅ The queen is running");
            } else {
                tracing::info!("❌ The queen is not running");
            }
            Ok(())
        }
        QueenAction::Rebuild => rebuild_local(&QUEEN).await,
        QueenAction::Install { binary } => {
            let config = InstallConfig {
                daemon_name: QUEEN.program.to_string(),
                local_binary_path: binary.map(std::path::PathBuf::from),
                force_reinstall: false, // Normal install should check if already exists
            };
            install_daemon(config).await
        }
        QueenAction::Uninstall => uninstall_local(&QUEEN).await,
    }
}
