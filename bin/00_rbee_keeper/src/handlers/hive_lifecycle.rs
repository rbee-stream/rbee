//! Hive lifecycle command handlers (start, stop, status, install, etc.)
//!
//! Use lifecycle-local for localhost, lifecycle-ssh for remote (conditional dispatch)

use anyhow::Result;
use clap::Subcommand;
use rbee_daemon::HIVE;

use crate::daemons::{local_status, rebuild_local, remote_token, start_local, stop_local, uninstall_local};
use crate::hives;
use crate::ssh_resolver::resolve_ssh_config; // SSH config middleware

#[derive(Subcommand)]
pub enum HiveLifecycleAction {
    /// List the machines whose hives the queen and `rbee` use
    #[command(visible_alias = "ls")]
    List,
    /// Put a machine on that list, or change it. Its token comes from stdin, or is asked for
    Add {
        /// Name of your choice, for `--hive`
        name: String,
        /// Address of its hive, e.g. http://192.168.1.5:7835
        url: String,
        /// Its name in ~/.ssh/config. A machine that is changed keeps the one it has
        #[arg(long)]
        ssh: Option<String>,
    },
    /// Take a machine off that list
    Remove { name: String },
    /// Start rbee-hive
    Start {
        /// Host alias (default: localhost, or use SSH config entry)
        #[arg(short = 'a', long = "host", default_value = "localhost")]
        alias: String,
        /// HTTP port (default: 7835)
        #[arg(short = 'p', long = "port")]
        port: Option<u16>,
    },
    /// Stop rbee-hive
    Stop {
        /// Host alias (default: localhost, or use SSH config entry)
        #[arg(short = 'a', long = "host", default_value = "localhost")]
        alias: String,
        /// HTTP port of a hive on another machine (default: 7835)
        #[arg(short = 'p', long = "port")]
        port: Option<u16>,
    },
    /// Check hive status
    Status {
        /// Host alias (default: localhost, or use SSH config entry)
        #[arg(short = 'a', long = "host", default_value = "localhost")]
        alias: String,
    },
    /// Install rbee-hive binary
    Install {
        /// Host alias (default: localhost, or use SSH config entry)
        #[arg(short = 'a', long = "host", default_value = "localhost")]
        alias: String,
        /// Binary type (release for production, dev/debug for development)
        #[arg(short = 'b', long = "binary")]
        binary: Option<String>,
    },
    /// Uninstall rbee-hive binary
    Uninstall {
        /// Host alias (default: localhost, or use SSH config entry)
        #[arg(short = 'a', long = "host", default_value = "localhost")]
        alias: String,
    },
    /// Rebuild rbee-hive binary (cargo build)
    Rebuild {
        /// Host alias (default: localhost, or use SSH config entry)
        #[arg(short = 'a', long = "host", default_value = "localhost")]
        alias: String,
    },
}

pub async fn handle_hive_lifecycle(action: HiveLifecycleAction) -> Result<()> {
    match action {
        HiveLifecycleAction::List => hives::list(),
        HiveLifecycleAction::Add { name, url, ssh } => hives::add(&name, &url, ssh),
        HiveLifecycleAction::Remove { name } => hives::remove(&name),
        HiveLifecycleAction::Start { alias, port } if alias == "localhost" => start_local(&HIVE, port).await,
        HiveLifecycleAction::Start { alias, port } => {
            let port = port.unwrap_or(HIVE.default_port);
            let ssh = resolve_ssh_config(&alias)?;
            let health_url = format!("http://{}:{port}/health", ssh.hostname);
            let args = vec!["--port".to_string(), port.to_string()];
            let daemon_config = lifecycle_ssh::HttpDaemonConfig::new("rbee-hive", &health_url).with_args(args);
            let config = lifecycle_ssh::StartConfig { ssh_config: ssh, daemon_config };
            lifecycle_ssh::start_daemon(config).await?;
            Ok(())
        }
        HiveLifecycleAction::Stop { alias, .. } if alias == "localhost" => stop_local(&HIVE).await,
        HiveLifecycleAction::Stop { alias, port } => {
            let port = port.unwrap_or(HIVE.default_port);
            let ssh = resolve_ssh_config(&alias)?;
            let config = lifecycle_ssh::StopConfig {
                daemon_name: "rbee-hive".to_string(),
                shutdown_url: format!("http://{}:{port}/v1/shutdown", ssh.hostname),
                health_url: format!("http://{}:{port}/health", ssh.hostname),
                token: remote_token(),
                ssh_config: ssh,
            };
            lifecycle_ssh::stop_daemon(config).await
        }

        HiveLifecycleAction::Status { alias } => {
            // Conditional dispatch - localhost uses lifecycle-local, remote uses lifecycle-ssh
            if alias == "localhost" {
                if local_status(&HIVE).await?.is_running {
                    tracing::info!("✅ hive '{}' is running", alias);
                } else {
                    tracing::info!("❌ hive '{}' is not running", alias);
                }
            } else {
                // Remote - use lifecycle-ssh
                let ssh = resolve_ssh_config(&alias)?;
                let health_url = format!("http://{}:7835/health", ssh.hostname);
                let status = lifecycle_ssh::check_daemon_health(&health_url, "rbee-hive", &ssh).await;

                if status.is_running {
                    tracing::info!("✅ hive '{}' is running on {}", alias, health_url);
                } else {
                    tracing::info!("❌ hive '{}' is not running on {}", alias, health_url);
                }
            }
            Ok(())
        }

        HiveLifecycleAction::Install { alias, binary } => {
            // Conditional dispatch - localhost uses lifecycle-local, remote uses lifecycle-ssh
            if alias == "localhost" {
                // Localhost - use lifecycle-local (no SSH)
                let config = lifecycle_local::InstallConfig {
                    daemon_name: "rbee-hive".to_string(),
                    local_binary_path: binary.clone().map(|b| b.into()),
                    force_reinstall: false, // Normal install should check if already exists
                };
                lifecycle_local::install_daemon(config).await
            } else {
                // Remote - use lifecycle-ssh
                let ssh = resolve_ssh_config(&alias)?;
                let config = lifecycle_ssh::InstallConfig {
                    daemon_name: "rbee-hive".to_string(),
                    ssh_config: ssh,
                    local_binary_path: binary.map(|b| b.into()),
                    force_reinstall: false, // Normal install should check if already exists
                };
                lifecycle_ssh::install_daemon(config).await
            }
        }
        HiveLifecycleAction::Uninstall { alias } => {
            // Conditional dispatch - localhost uses lifecycle-local, remote uses lifecycle-ssh
            if alias == "localhost" {
                uninstall_local(&HIVE).await
            } else {
                // Remote - use lifecycle-ssh
                let ssh = resolve_ssh_config(&alias)?;
                let health_url = format!("http://{}:7835", ssh.hostname);
                let config = lifecycle_ssh::UninstallConfig {
                    daemon_name: "rbee-hive".to_string(),
                    ssh_config: ssh,
                    health_url: Some(health_url),
                    health_timeout_secs: Some(2),
                };
                lifecycle_ssh::uninstall_daemon(config).await
            }
        }
        HiveLifecycleAction::Rebuild { alias } => {
            // Conditional dispatch - localhost uses lifecycle-local, remote uses lifecycle-ssh
            if alias == "localhost" {
                rebuild_local(&HIVE).await
            } else {
                // Remote - use lifecycle-ssh
                let ssh = resolve_ssh_config(&alias)?;
                let health_url = format!("http://{}:7835/health", ssh.hostname);
                let args = ["--port", "7835"].map(str::to_string).to_vec();
                let daemon_config = lifecycle_ssh::HttpDaemonConfig::new("rbee-hive", &health_url).with_args(args);
                let config = lifecycle_ssh::RebuildConfig {
                    daemon_name: "rbee-hive".to_string(),
                    ssh_config: ssh,
                    daemon_config,
                    token: remote_token(),
                };
                lifecycle_ssh::rebuild_daemon(config).await
            }
        }
    }
}
