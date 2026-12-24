//! The daemons that the keeper talks to: where they run, and what they must be shown

use anyhow::{bail, Result};
use lifecycle_local::{RebuildConfig, StartConfig, StopConfig};
use rbee_daemon::{local, Address, Daemon, Settings, Source, State, HIVE};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use crate::ssh_resolver::resolve_ssh_config;

fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

pub(crate) fn state_dir() -> Result<PathBuf> {
    rbee_daemon::state_dir(variable)
}

/// The daemon of this account. An error when it does not run.
pub(crate) fn local_address(daemon: &Daemon) -> Result<Address> {
    local(&state_dir()?, daemon)
}

/// Where the daemon of this account tells its health, `None` when it does not run
pub(crate) fn local_health_url(daemon: &Daemon) -> Result<Option<String>> {
    Ok(match rbee_daemon::read(&state_dir()?, daemon)? {
        State::Running { record, .. } => Some(format!("{}/health", record.url())),
        State::Starting { .. } | State::Stopped => None,
    })
}

/// The secret of the hives on other machines
pub(crate) fn remote_token() -> Option<String> {
    variable("RBEE_TOKEN").map(|token| token.trim().to_string()).filter(|token| !token.is_empty())
}

/// Address of the hive on the machine `alias` of ~/.ssh/config, or on the host of that name
pub(crate) fn remote_hive_url(alias: &str) -> String {
    let host = resolve_ssh_config(alias).map_or_else(|_| alias.to_string(), |ssh| ssh.hostname);
    format!("http://{host}:{}", HIVE.default_port)
}

/// The settings that `daemon` takes when it starts now, with `port` on its command line. An error when they are wrong.
fn settings(daemon: &'static Daemon, port: Option<u16>) -> Result<Settings> {
    Settings::read(daemon, &Source::read(daemon, rbee_daemon::environment())?, port)
}

/// Whether to start a daemon that must listen on `wanted`; not when it already does. An error when it runs elsewhere,
/// because an account has only one.
fn must_start(program: &str, state: &State, wanted: (IpAddr, u16)) -> Result<bool> {
    match state {
        State::Stopped => Ok(true),
        State::Starting { pid } => bail!("{program} already starts as process {pid}"),
        State::Running { record, .. } if (record.bind, record.port) == wanted => Ok(false),
        State::Running { pid, record } => {
            let (now, wanted) = (SocketAddr::new(record.bind, record.port), SocketAddr::from(wanted));
            bail!("{program} already runs as process {pid} on {now}. Stop it first to start it on {wanted}")
        }
    }
}

pub(crate) async fn start_local(daemon: &'static Daemon, port: Option<u16>) -> Result<()> {
    let (settings, state_dir) = (settings(daemon, port)?, state_dir()?);
    let state = rbee_daemon::read(&state_dir, daemon)?;
    if !must_start(daemon.program, &state, (settings.bind, settings.port))? {
        tracing::info!("{} already runs on {}", daemon.program, SocketAddr::new(settings.bind, settings.port));
        return Ok(());
    }
    let args = port.map(|port| vec!["--port".to_string(), port.to_string()]).unwrap_or_default();
    lifecycle_local::start_daemon(StartConfig { daemon, state_dir, args }).await?;
    Ok(())
}

pub(crate) async fn stop_local(daemon: &'static Daemon) -> Result<()> {
    lifecycle_local::stop_daemon(StopConfig { daemon, state_dir: state_dir()? }).await
}

pub(crate) async fn rebuild_local(daemon: &'static Daemon) -> Result<()> {
    settings(daemon, None)?;
    lifecycle_local::rebuild_daemon(RebuildConfig { daemon, state_dir: state_dir()?, args: vec![] }).await
}

pub(crate) async fn uninstall_local(daemon: &Daemon) -> Result<()> {
    let config = lifecycle_local::UninstallConfig {
        daemon_name: daemon.program.to_string(),
        health_url: local_health_url(daemon)?,
        health_timeout_secs: Some(2),
    };
    lifecycle_local::uninstall_daemon(config).await
}

pub(crate) async fn local_status(daemon: &Daemon) -> Result<lifecycle_local::DaemonStatus> {
    let health_url = local_health_url(daemon)?;
    Ok(lifecycle_local::check_daemon_health(health_url.as_deref(), daemon.program).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbee_daemon::Record;

    #[test]
    fn a_daemon_starts_only_when_it_does_not_run() {
        let running = |bind: &str| State::Running {
            pid: 42,
            record: Record {
                port: 7835,
                bind: bind.parse().unwrap(),
                version: "0.2.0".into(),
                token: None,
                supervised: false,
            },
        };
        let must_start = |state: &State, bind: &str, port| {
            must_start("rbee-hive", state, (bind.parse().unwrap(), port)).map_err(|error| error.to_string())
        };
        assert_eq!(must_start(&State::Stopped, "127.0.0.1", 7835), Ok(true));
        assert_eq!(must_start(&running("127.0.0.1"), "127.0.0.1", 7835), Ok(false));

        let error = must_start(&running("127.0.0.1"), "127.0.0.1", 7999).unwrap_err();
        assert!(error.starts_with("rbee-hive already runs as process 42 on 127.0.0.1:7835."), "{error}");
        // Open to the network now, which is not what was asked, or the other way round
        assert!(must_start(&running("0.0.0.0"), "127.0.0.1", 7835).is_err());
        assert!(must_start(&running("127.0.0.1"), "0.0.0.0", 7835).is_err());

        let error = must_start(&State::Starting { pid: 42 }, "127.0.0.1", 7835).unwrap_err();
        assert_eq!(error, "rbee-hive already starts as process 42");
    }
}
