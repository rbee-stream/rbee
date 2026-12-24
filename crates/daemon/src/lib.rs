//! What queen and hive share: their settings, who may call them, the server around their routes, and the record that
//! says where they run.

mod access;
mod instance;
mod serve;
mod settings;

pub use access::Access;
pub use instance::{local, local_url, read, state_dir, Address, Instance, Peers, Record, State};
pub use serve::{app, exit, listen, log_to_stderr, serve, stop_on_signals};
pub use settings::{check_bind, environment, Settings, Source};

/// One of the two daemons
#[derive(Debug, PartialEq, Eq)]
pub struct Daemon {
    /// In messages and file names
    pub name: &'static str,
    pub program: &'static str,
    pub default_port: u16,
    pub port_var: &'static str,
    /// The setting with the secret that callers must show
    pub token_var: &'static str,
}

pub static HIVE: Daemon = Daemon {
    name: "hive",
    program: "rbee-hive",
    default_port: 7835,
    port_var: "HIVE_PORT",
    token_var: "RBEE_TOKEN",
};

pub static QUEEN: Daemon = Daemon {
    name: "queen",
    program: "queen-rbee",
    default_port: 7833,
    port_var: "QUEEN_PORT",
    token_var: "RBEE_API_KEY",
};
