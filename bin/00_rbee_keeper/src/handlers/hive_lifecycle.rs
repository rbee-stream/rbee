//! The commands for the hive of this machine and of others, and for the list of machines

use anyhow::Result;
use clap::Subcommand;
use std::path::PathBuf;
use std::process::ExitCode;

use crate::daemon::print_status;
use crate::hives::{self, Running};

#[derive(Subcommand)]
pub enum HiveLifecycleAction {
    /// List the machines whose hives the queen and `rbee` use
    #[command(visible_alias = "ls")]
    List,
    /// Put a machine on that list, or change it. Its token comes from stdin, or is asked for
    Add {
        /// Name of your choice, for `--hive`
        name: String,
        /// Address of its hive, e.g. http://192.168.1.5:PORT. `rbee-hive share` prints the port
        url: String,
        /// Its name in ~/.ssh/config. A machine that is changed keeps the one it has
        #[arg(long)]
        ssh: Option<String>,
    },
    /// Take a machine off that list
    Remove { name: String },
    /// Start a hive. One on another machine is made reachable from here with a token, and put on the list
    Start {
        /// Machine on the list, or a name for ssh
        #[arg(default_value = "localhost")]
        name: String,
    },
    /// Stop a hive
    Stop {
        /// Machine on the list, or a name for ssh
        #[arg(default_value = "localhost")]
        name: String,
    },
    /// Stop a hive and start it with the settings of now
    Restart {
        /// Machine on the list, or a name for ssh
        #[arg(default_value = "localhost")]
        name: String,
    },
    /// Print whether and where a hive runs, as JSON. The exit code is 3 when it does not run
    Status {
        /// Machine on the list, or a name for ssh
        #[arg(default_value = "localhost")]
        name: String,
    },
    /// Print the code with which a browser can use a hive
    PairCode {
        /// Machine on the list
        #[arg(default_value = "localhost")]
        name: String,
    },
    /// Install rbee on another machine, in the version of this program. A hive that runs there is started again
    Install {
        /// Machine on the list, or a name for ssh
        name: String,
        /// Install this rbee-hive program instead of a release
        #[arg(short, long)]
        binary: Option<PathBuf>,
    },
    /// Stop a hive, remove its program, and take the machine off the list
    Uninstall {
        /// Machine on the list, or a name for ssh
        name: String,
    },
}

pub async fn handle_hive_lifecycle(action: HiveLifecycleAction) -> Result<ExitCode> {
    match action {
        HiveLifecycleAction::List => hives::list()?,
        HiveLifecycleAction::Add { name, url, ssh } => hives::add(&name, &url, ssh)?,
        HiveLifecycleAction::Remove { name } => hives::remove(&name)?,
        HiveLifecycleAction::Start { name } => tell(&name, &hives::start(&name).await?),
        HiveLifecycleAction::Stop { name } => tracing::info!("On '{name}': {}", hives::stop(&name).await?.trim()),
        HiveLifecycleAction::Restart { name } => match hives::restart(&name).await? {
            Some(running) => tell(&name, &running),
            None => tracing::info!("The hive on '{name}' runs again. `rbee hive start {name}` puts it on the list"),
        },
        HiveLifecycleAction::Status { name } => return print_status(&hives::status(&name).await?),
        HiveLifecycleAction::PairCode { name } => println!("{}", hives::pairing_code(&name).await?),
        HiveLifecycleAction::Install { name, binary } => {
            tracing::info!("Installing on '{name}'");
            let version = hives::install(&name, binary.as_deref()).await?;
            tracing::info!("'{name}' has {version}. Start it with: rbee hive start {name}");
        }
        HiveLifecycleAction::Uninstall { name } => {
            let left = hives::uninstall(&name).await?;
            tracing::info!("'{name}' has no rbee-hive any more");
            if !left.is_empty() {
                tracing::info!("These stay on '{name}'. Remove them there when you do not need them:\n{}", left.join("\n"));
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn tell(name: &str, Running { url, code, log }: &Running) {
    tracing::info!("The hive on '{name}' runs on {url}\nPairing code for a browser: {code}");
    if let Some(log) = log {
        tracing::info!("Its log: {log}");
    }
}
