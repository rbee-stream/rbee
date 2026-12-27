//! What queen and hive share: their settings, who may call them, the server around their routes, the record that says
//! where they run, the commands that start and stop them, and the list of machines with a hive.

mod access;
mod instance;
pub mod machines;
mod process;
mod serve;
mod settings;
mod share;

use std::path::{Path, PathBuf};
use std::time::Duration;

pub use access::{hostname, Access};
pub use instance::{local, read, state_dir, Address, Record, State};
pub use machines::Machine;
pub use process::{control, Command, Control, RunArgs, Status, OTHER_SETTINGS, STOPPED};
pub use serve::{app, exit, listen, serve, Listener};
pub use settings::{environment, read_kept, write_private, Settings, Source};
pub use share::{share, shared, Shared};

/// All programs of rbee have the same.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// One of the two daemons
#[derive(Debug)]
pub struct Daemon {
    /// In messages and file names
    pub name: &'static str,
    pub program: &'static str,
    pub default_port: u16,
    pub port_var: &'static str,
    /// The setting with the secret that callers must show
    pub token_var: &'static str,
    /// The file in ~/.config/rbee with that secret, for when the setting is not there
    pub token_file: Option<&'static str>,
    /// All settings that it reads from its environment or its file
    pub settings: &'static [&'static str],
    /// Those of them that it reads again from its file while it runs, so that a change there needs no restart
    pub read_again: &'static [&'static str],
    /// How long it may take until it is ready
    pub start_limit: Duration,
    /// How long it may take to end after it was told to
    pub stop_limit: Duration,
}

impl Daemon {
    /// The user unit of systemd that runs it, where there is one
    fn unit(&self) -> String {
        format!("rbee-{}.service", self.name)
    }

    /// The log of a daemon that `start` started without systemd
    fn log_file(&self, state_dir: &Path) -> PathBuf {
        state_dir.join(format!("{}.log", self.name))
    }
}

pub static HIVE: Daemon = Daemon {
    name: "hive",
    program: "rbee-hive",
    default_port: rbee_contract::HIVE_PORT,
    port_var: "HIVE_PORT",
    token_var: "RBEE_TOKEN",
    token_file: Some("token"),
    settings: &[
        "HIVE_PORT",
        "RBEE_BIND_ADDR",
        "RBEE_TOKEN",
        "RBEE_ALLOWED_ORIGINS",
        "RBEE_TRUSTED_HOSTS",
        "RBEE_RELEASE_URL",
        "RBEE_SLEEP_AFTER",
        "HF_ENDPOINT",
        "HF_HOME",
        "HF_TOKEN",
        "LD_LIBRARY_PATH",
        "RUST_LOG",
    ],
    read_again: &[],
    start_limit: Duration::from_secs(30),
    stop_limit: Duration::from_secs(30),
};

pub static QUEEN: Daemon = Daemon {
    name: "queen",
    program: "queen-rbee",
    default_port: rbee_contract::QUEEN_PORT,
    port_var: "QUEEN_PORT",
    token_var: "RBEE_API_KEY",
    token_file: None,
    settings: &[
        "QUEEN_PORT",
        "RBEE_BIND_ADDR",
        "RBEE_API_KEY",
        "RBEE_ALLOWED_ORIGINS",
        "RBEE_TRUSTED_HOSTS",
        "RBEE_HIVES",
        "RBEE_TOKEN",
        "RBEE_RELEASE_URL",
        "RUST_LOG",
    ],
    read_again: &["RBEE_HIVES", "RBEE_TOKEN", "RBEE_RELEASE_URL"],
    start_limit: Duration::from_secs(30),
    stop_limit: Duration::from_secs(30),
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_units_of_systemd_run_the_programs_as_the_commands_do() {
        let units = [
            (&HIVE, include_str!("../../../deploy/systemd/rbee-hive.service")),
            (&QUEEN, include_str!("../../../deploy/systemd/rbee-queen.service")),
        ];
        for (daemon, unit) in units {
            for line in [
                format!("ExecStart=%h/.local/bin/{} run", daemon.program),
                format!("RestartPreventExitStatus={OTHER_SETTINGS}"),
                format!("TimeoutStopSec={}", daemon.stop_limit.as_secs()),
                format!("#   curl -fsSL https://github.com/rbee-stream/rbee/releases/latest/download/{} \\", daemon.unit()),
                format!("#     -o ~/.config/systemd/user/{}", daemon.unit()),
            ] {
                assert!(unit.lines().any(|found| found == line), "{}: {line}", daemon.unit());
            }
            assert!(rbee_contract::CANCEL_WAIT + rbee_jobs::DRAIN < daemon.stop_limit);
        }
    }
}
