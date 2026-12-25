//! The machines with a hive: the list as the user changes and reads it, and the commands for the hive of one. These are
//! the same for this machine and for others, where they run over ssh.

use anyhow::{bail, Context, Result};
use rbee_contract::MachineSource;
use rbee_daemon::machines::{self, INSTALL, LOCALHOST};
use rbee_daemon::{Machine, Shared, Source, Status, HIVE, QUEEN};
use rbee_jobs::ClientError;
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};
use std::path::Path;

use crate::job::hive_client;
use crate::target::{quote, ssh_hostname, Target};
use crate::{daemon, Tell};

/// The settings of the queen, which has the list of machines
fn queen_settings() -> Result<Source> {
    Source::read(&QUEEN, rbee_daemon::environment())
}

fn machines() -> Result<Vec<Machine>> {
    machines::load(&queen_settings()?)
}

/// The machine that the list calls `name`. An error when there is none.
pub(crate) fn find(name: &str) -> Result<Machine> {
    Ok(machines::find(machines()?, name)?)
}

/// The machine that the list calls `name`
fn listed(name: &str) -> Result<Option<Machine>> {
    Ok(machines()?.into_iter().find(|machine| machine.name == name))
}

/// Where the hive of a machine answers, and with which token. An error when it does not run on this machine.
#[cfg(feature = "gui")]
pub(crate) fn address(name: &str) -> Result<rbee_daemon::Address> {
    Ok(find(name)?.address()?)
}

/// The name for ssh of a machine: the one in the list, or else its name
fn ssh_name(name: &str, listed: Option<&Machine>) -> String {
    listed.and_then(|machine| machine.ssh.clone()).unwrap_or_else(|| name.to_string())
}

fn target(name: &str) -> Result<Target> {
    match name {
        LOCALHOST => Ok(Target::Local),
        _ => Target::ssh(&ssh_name(name, listed(name)?.as_ref())),
    }
}

/// A hive that runs and can be reached from here
#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct Running {
    pub(crate) url: String,
    /// With which a browser gets a token
    pub(crate) code: String,
    /// The file, or the command that shows it
    pub(crate) log: Option<String>,
}

/// Start the hive of a machine. Another machine is first made to listen for this one, and is on the list after that.
pub(crate) async fn start(name: &str, tell: Tell<'_>) -> Result<Running> {
    tell(&format!("Starting the hive on '{name}'"));
    if name == LOCALHOST {
        daemon::run(&HIVE, name, &Target::Local, &["start"]).await?;
        return running(name).await;
    }
    machines::check_change(&queen_settings()?, name)?;
    run_and_list(name, &["share"], "start").await
}

/// Start the hive of a machine again. `None` for one that is not on the list, so that its address is not known here.
pub(crate) async fn restart(name: &str, tell: Tell<'_>) -> Result<Option<Running>> {
    tell(&format!("Starting the hive on '{name}' again"));
    let source = listed(name)?.map(|machine| machine.source);
    if source == Some(MachineSource::File) {
        return run_and_list(name, &["share", "--show"], "restart").await.map(Some);
    }
    daemon::run(&HIVE, name, &target(name)?, &["restart"]).await?;
    match source {
        Some(_) => running(name).await.map(Some),
        None => Ok(None),
    }
}

/// Run `command` for the hive of another machine, and give the list the token and the address that it has with it.
/// `share` tells these.
async fn run_and_list(name: &str, share: &[&str], command: &str) -> Result<Running> {
    let queen = queen_settings()?;
    let listed = listed(name)?;
    let alias = ssh_name(name, listed.as_ref());
    let target = Target::ssh(&alias)?;
    let shared: Shared = serde_json::from_str(&daemon::run(&HIVE, name, &target, share).await?.out)
        .with_context(|| format!("{} on '{name}' gave no address", HIVE.program))?;
    let own_url = own_url(&shared, &alias).await?;
    // One that the user chose can go through a proxy or have a better name.
    let Some(url) = listed.and_then(|machine| machine.url).or_else(|| own_url.clone()) else {
        bail!(
            "The hive on '{name}' listens on {}, where only that machine reaches it. To open it, run there: {} share \
             --bind 0.0.0.0",
            shared.bind,
            HIVE.program
        );
    };
    // The list changes only when the hive has these settings.
    daemon::run(&HIVE, name, &target, &[command]).await?;
    let save = |url: &str| machines::add(&queen, name, url, Some(alias.clone()), shared.token.clone());
    save(&url)?;
    match (running(name).await, own_url) {
        // Something else can answer at the address that the hive had before.
        (Err(error), Some(own_url)) if own_url != url => {
            save(&own_url)?;
            if let Ok(running) = running(name).await {
                return Ok(running);
            }
            save(&url)?;
            Err(error)
        }
        (outcome, _) => outcome,
    }
}

/// Where a hive listens, as seen from here. `None` when only its own machine reaches it.
async fn own_url(shared: &Shared, alias: &str) -> Result<Option<String>> {
    let host = match shared.bind {
        ip if ip.is_loopback() => return Ok(None),
        ip if ip.is_unspecified() => ssh_hostname(alias).await?,
        ip => ip.to_string(),
    };
    Ok(Some(url_of(&host, shared.port)))
}

fn url_of(host: &str, port: u16) -> String {
    match host.parse::<IpAddr>() {
        Ok(ip) => format!("http://{}", SocketAddr::new(ip, port)),
        Err(_) => format!("http://{host}:{port}"),
    }
}

/// Ask a hive that was just started for its code, and with that whether it can be reached from here.
async fn running(name: &str) -> Result<Running> {
    let Status::Running { port, log, .. } = status(name).await? else {
        bail!("The hive on '{name}' started, but does not run any more");
    };
    let code = pairing_code(name).await.map_err(|error| match error.downcast_ref() {
        Some(ClientError::Unreachable { .. }) => error.context(format!(
            "The hive on '{name}' runs, but this machine does not reach it. Open TCP port {port} there"
        )),
        _ => error,
    })?;
    let url = listed(name)?.and_then(|machine| machine.url).unwrap_or_default();
    Ok(Running { url, code, log })
}

/// Tells what the hive said.
pub(crate) async fn stop(name: &str, tell: Tell<'_>) -> Result<()> {
    tell(daemon::run(&HIVE, name, &target(name)?, &["stop"]).await?.err.trim());
    Ok(())
}

pub(crate) async fn status(name: &str) -> Result<Status> {
    daemon::status(&HIVE, name, &target(name)?).await
}

/// The code with which a browser gets a token of its own from the hive of a machine
pub(crate) async fn pairing_code(name: &str) -> Result<String> {
    #[derive(Deserialize)]
    struct Pairing {
        code: String,
    }
    Ok(hive_client(name)?.get::<Pairing>("/v1/pair/code").await?.code)
}

/// The installer of the releases, which also runs for `curl https://rbee.stream/install`
const INSTALLER: &[u8] = include_bytes!("../../../install.sh");

/// Puts the program from stdin in the place of the installed one, when it runs there
const INSTALL_BINARY: &str = r#"set -e
mkdir -p "$HOME/.local/bin"
cd "$HOME/.local/bin"
trap 'rm -f .rbee-hive.new' EXIT
cat > .rbee-hive.new
chmod 755 .rbee-hive.new
case "$(./.rbee-hive.new --version)" in
  "rbee-hive "*) mv -f .rbee-hive.new rbee-hive ;;
  *) echo "That file is no rbee-hive that runs on this machine" >&2; exit 1 ;;
esac"#;

/// Install the hive of this version, or the one in the file `binary`, on another machine. One that ran is started again
/// with it. Returns the installed version.
pub(crate) async fn install(name: &str, binary: Option<&Path>, tell: Tell<'_>) -> Result<String> {
    let (version, runs) = put_program(name, binary, tell).await?;
    if runs {
        restart(name, tell).await.with_context(|| not_ready(name, &version))?;
    }
    Ok(version)
}

/// [`install`] a hive and let it run with that program. The machine is on the list after that.
pub(crate) async fn install_and_start(name: &str, binary: Option<&Path>, tell: Tell<'_>) -> Result<Running> {
    let source = listed(name)?.map(|machine| machine.source);
    if source != Some(MachineSource::Environment) {
        machines::check_change(&queen_settings()?, name)?;
    }
    let (version, runs) = put_program(name, binary, tell).await?;
    let command = if runs { "restart" } else { "start" };
    tell(&format!("Starting the hive on '{name}'"));
    let outcome = match source {
        // The user wrote its address in the settings of the queen.
        Some(MachineSource::Environment) => {
            let target = target(name)?;
            async {
                daemon::run(&HIVE, name, &target, &[command]).await?;
                running(name).await
            }
            .await
        }
        // As in `restart`: one that the list has keeps its settings.
        Some(_) if runs => run_and_list(name, &["share", "--show"], command).await,
        _ => run_and_list(name, &["share"], command).await,
    };
    outcome.with_context(|| not_ready(name, &version))
}

fn not_ready(name: &str, version: &str) -> String {
    format!("'{name}' has {version} now, but its hive is not ready")
}

/// Put the program of a hive on another machine. Returns its version, and whether a hive runs there.
async fn put_program(name: &str, binary: Option<&Path>, tell: Tell<'_>) -> Result<(String, bool)> {
    if name == LOCALHOST {
        bail!("Install the programs on this machine with: {INSTALL}");
    }
    let target = target(name)?;
    tell(&format!("Installing on '{name}'"));
    let done = match binary {
        Some(path) => {
            let program = std::fs::read(path).with_context(|| path.display().to_string())?;
            target.script(INSTALL_BINARY, &program).await?
        }
        None => {
            let script = concat!("VERSION=", env!("CARGO_PKG_VERSION"), " exec sh -s");
            target.script(script, INSTALLER).await?
        }
    };
    if done.code != 0 {
        bail!("Could not install {} on '{name}': {}", HIVE.program, done.reason());
    }
    let version = daemon::run(&HIVE, name, &target, &["--version"]).await?.out.trim().to_string();
    // Asked of the new program, because the one before can be one that does not work.
    let runs = status(name).await? != Status::Stopped;
    Ok((version, runs))
}

/// Prints what stays.
const UNINSTALL: &str = r#"rm -f "$HOME/.local/bin/rbee-hive" || exit 1
for path in .config/rbee .local/state/rbee .cache/rbee Library/Caches/rbee .config/systemd/user/rbee-hive.service; do
  if [ -e "$HOME/$path" ]; then echo "$HOME/$path"; fi
done"#;

/// Stop the hive of a machine, remove its program, and take the machine off the list. Returns the paths that stay there.
/// An error when there is a program that something else installed.
pub(crate) async fn uninstall(name: &str, tell: Tell<'_>) -> Result<Vec<String>> {
    let queen = queen_settings()?;
    let on_list = name != LOCALHOST && listed(name)?.is_some();
    if on_list {
        machines::check_change(&queen, name)?;
    }
    let target = target(name)?;
    let elsewhere = |place: &str| {
        let program = HIVE.program;
        format!("{program} on '{name}' is {place}. Only one in ~/.local/bin is removed from here. Remove it there")
    };
    if let Some(place) = target.place(HIVE.program).await? {
        if !place.ends_with("/.local/bin/rbee-hive") {
            bail!(elsewhere(&place));
        }
        let version = target.script(&format!("{} --version", quote(&place)), b"").await?;
        if version.code == 0 && version.out.starts_with(HIVE.program) {
            daemon::run(&HIVE, name, &target, &["stop"]).await?;
        } else {
            tell(&format!("{place} on '{name}' does not work, so it could not stop a hive that runs there"));
        }
    }
    let done = target.script(UNINSTALL, b"").await?;
    if done.code != 0 {
        bail!("Could not remove {} from '{name}': {}", HIVE.program, done.reason());
    }
    if let Some(place) = target.place(HIVE.program).await? {
        bail!(elsewhere(&place));
    }
    if on_list {
        machines::remove(&queen, name)?;
    }
    Ok(done.out.lines().map(str::to_string).collect())
}

/// Put a machine on the list, or change it. Returns whether it was there.
pub(crate) fn add(name: &str, url: &str, ssh: Option<String>, token: Option<String>) -> Result<bool> {
    machines::add(&queen_settings()?, name, url, ssh, token)
}

pub(crate) fn remove(name: &str) -> Result<()> {
    machines::remove(&queen_settings()?, name)
}

/// A machine on the list, without its secret
#[derive(Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "gui", derive(specta::Type))]
pub(crate) struct ListedMachine {
    pub(crate) name: String,
    /// Address of its hive. `None` for this machine when its hive does not run
    pub(crate) url: Option<String>,
    /// Its name for ssh
    pub(crate) ssh: Option<String>,
    pub(crate) has_token: bool,
    pub(crate) source: MachineSource,
}

impl From<Machine> for ListedMachine {
    fn from(Machine { name, url, ssh, token, source }: Machine) -> Self {
        Self { name, url, ssh, has_token: token.is_some(), source }
    }
}

/// The names in the ssh configuration of machines that are not on the list
#[cfg(feature = "gui")]
pub(crate) fn unlisted_hosts() -> Result<Vec<String>> {
    Ok(unlisted(crate::ssh_hosts::ssh_hosts()?, &machines()?))
}

/// The `hosts` that are none of these machines. A machine is known by its name, and by the one it has for ssh.
#[cfg(feature = "gui")]
fn unlisted(mut hosts: Vec<String>, machines: &[Machine]) -> Vec<String> {
    hosts.retain(|host| !machines.iter().any(|machine| machine.name == *host || machine.ssh.as_ref() == Some(host)));
    hosts
}

/// The machines whose hives the queen and `rbee` use, of which this one is always one
pub(crate) fn list() -> Result<Vec<ListedMachine>> {
    Ok(machines()?.into_iter().map(ListedMachine::from).collect())
}

#[cfg(all(test, feature = "gui"))]
mod tests {
    use super::*;

    #[test]
    fn a_machine_that_is_listed_under_another_name_is_not_offered_again() {
        let machine = |name: &str, ssh: Option<&str>| Machine {
            name: name.into(),
            url: None,
            ssh: ssh.map(str::to_string),
            token: None,
            source: MachineSource::File,
        };
        let listed = [machine("gpu", Some("gaming-pc")), machine("mac", None), machine(LOCALHOST, None)];
        let hosts = ["gaming-pc", "gpu", "mac", "localhost", "new-pc"].map(str::to_string);
        assert_eq!(unlisted(hosts.to_vec(), &listed), ["new-pc"]);
    }
}
