//! The machines with a hive: the list as the user changes and reads it, and the commands for the hive of one. These are
//! the same for this machine and for others, where they run over ssh.

use anyhow::{bail, Context, Result};
use rbee_contract::{MachineSource, PairCode};
use rbee_daemon::machines::{self, install_command, LOCALHOST};
use rbee_daemon::{Address, Machine, Shared, Source, Status, HIVE, QUEEN};
use rbee_jobs::ClientError;
use serde::Serialize;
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

/// The machine that a person means with `name`: the one that the list calls so, or else the one that ssh does
fn meant<'a>(machines: &'a [Machine], name: &str) -> Result<Option<&'a Machine>> {
    if let Some(machine) = machines.iter().find(|machine| machine.name == name) {
        return Ok(Some(machine));
    }
    let for_ssh: Vec<&Machine> = machines.iter().filter(|machine| machine.ssh.as_deref() == Some(name)).collect();
    if for_ssh.len() > 1 {
        let names: Vec<&str> = for_ssh.iter().map(|machine| machine.name.as_str()).collect();
        bail!("Several machines on the list have the name '{name}' for ssh. Use one of: {}", names.join(", "));
    }
    Ok(for_ssh.first().copied())
}

/// The name on the list of the machine that is meant with `name`. One that is not there keeps the name.
pub(crate) fn own_name(name: &str) -> Result<String> {
    // Always on the list, and its hive can be asked and stopped also when the list can not be read.
    if name == LOCALHOST {
        return Ok(name.to_string());
    }
    Ok(meant(&machines()?, name)?.map_or(name, |machine| &machine.name).to_string())
}

/// The machine that the list calls `name`
fn listed(name: &str) -> Result<Option<Machine>> {
    Ok(machines()?.into_iter().find(|machine| machine.name == name))
}

/// Where the hive of a machine answers, and with which token. An error when it does not run on this machine.
pub(crate) fn address(name: &str) -> Result<Address> {
    Ok(machines::find(machines()?, name)?.address?)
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
    let name = &own_name(name)?;
    tell(&format!("Starting the hive on '{name}'"));
    check_name(name)?;
    run_hive(name, "start").await
}

/// Fails for a machine that is not on the list and can not be put there.
fn check_name(name: &str) -> Result<()> {
    match listed(name)? {
        Some(_) => Ok(()),
        None => machines::check_change(&queen_settings()?, name),
    }
}

/// Start the hive of a machine again. `None` for one that is not on the list, so that its address is not known here.
pub(crate) async fn restart(name: &str, tell: Tell<'_>) -> Result<Option<Running>> {
    let name = &own_name(name)?;
    tell(&format!("Starting the hive on '{name}' again"));
    if listed(name)?.is_some() {
        return run_hive(name, "restart").await.map(Some);
    }
    daemon::run(&HIVE, name, &target(name)?, &["restart"]).await?;
    Ok(None)
}

/// Start the hive of a machine, or `restart` one that ran, in the way that its place on the list asks for. One that is
/// not there gets a place.
async fn run_hive(name: &str, command: &str) -> Result<Running> {
    let share: &[&str] = match listed(name)?.map(|machine| machine.source) {
        // The record of this machine has its address, or the user wrote it in the settings of the queen.
        Some(MachineSource::Local | MachineSource::Environment) => {
            daemon::run(&HIVE, name, &target(name)?, &[command]).await?;
            return running(name).await;
        }
        // One that ran keeps its settings.
        Some(MachineSource::File) if command == "restart" => &["share", "--show"],
        Some(MachineSource::File) | None => &["share"],
    };
    run_and_list(name, share, command).await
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
    let Some(url) = listed.as_ref().and_then(Machine::url).map(str::to_string).or_else(|| own_url.clone()) else {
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
    Ok(Running { url: address(name)?.url, code, log })
}

/// Tells what the hive said.
pub(crate) async fn stop(name: &str, tell: Tell<'_>) -> Result<()> {
    let name = &own_name(name)?;
    tell(daemon::run(&HIVE, name, &target(name)?, &["stop"]).await?.err.trim());
    Ok(())
}

pub(crate) async fn status(name: &str) -> Result<Status> {
    let name = &own_name(name)?;
    daemon::status(&HIVE, name, &target(name)?).await
}

/// The code with which a browser gets a token of its own from the hive of a machine
pub(crate) async fn pairing_code(name: &str) -> Result<String> {
    Ok(hive_client(name)?.get::<PairCode>("/v1/pair/code").await?.code)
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
/// with it. Returns the installed version, and whether the hive runs now.
pub(crate) async fn install(name: &str, binary: Option<&Path>, tell: Tell<'_>) -> Result<(String, bool)> {
    let name = &own_name(name)?;
    let (version, runs) = put_program(name, binary, tell).await?;
    if runs {
        restart(name, tell).await.with_context(|| not_ready(name, &version))?;
    }
    Ok((version, runs))
}

/// [`install`] a hive and let it run with that program. The machine is on the list after that.
pub(crate) async fn install_and_start(name: &str, binary: Option<&Path>, tell: Tell<'_>) -> Result<Running> {
    let name = &own_name(name)?;
    check_name(name)?;
    let (version, runs) = put_program(name, binary, tell).await?;
    let command = if runs { "restart" } else { "start" };
    tell(&format!("Starting the hive on '{name}'"));
    run_hive(name, command).await.with_context(|| not_ready(name, &version))
}

fn not_ready(name: &str, version: &str) -> String {
    format!("'{name}' has {version} now, but its hive is not ready")
}

/// Put the program of a hive on another machine. Returns its version, and whether a hive runs there.
async fn put_program(name: &str, binary: Option<&Path>, tell: Tell<'_>) -> Result<(String, bool)> {
    if name == LOCALHOST {
        bail!("Install the programs on this machine with: {}", install_command(name));
    }
    let target = target(name)?;
    tell(&format!("Installing on '{name}'"));
    let done = match binary {
        Some(path) => {
            let program = std::fs::read(path).with_context(|| path.display().to_string())?;
            target.script(INSTALL_BINARY, &program).await?
        }
        None => {
            // A mirror that is set here is meant for the other machine too.
            let mirror = quote(&std::env::var("RBEE_RELEASE_URL").unwrap_or_default());
            let script = format!("VERSION={} RBEE_RELEASE_URL={mirror} exec sh -s", env!("CARGO_PKG_VERSION"));
            target.script(&script, INSTALLER).await?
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

/// Prints what stays. The other programs of the installer can be in use there.
const UNINSTALL: &str = r#"rm -f "$HOME/.local/bin/rbee-hive" || exit 1
for path in .local/bin/rbee .local/bin/queen-rbee .config/rbee .local/state/rbee .local/share/rbee .cache/rbee .config/systemd/user/rbee-hive.service; do
  if [ -e "$HOME/$path" ]; then echo "$HOME/$path"; fi
done"#;

/// Stop the hive of a machine, remove its program, and take the machine off the list. Returns the paths that stay there.
/// An error when there is a program that something else installed.
pub(crate) async fn uninstall(name: &str, tell: Tell<'_>) -> Result<Vec<String>> {
    let name = &own_name(name)?;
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

/// Take a machine off the list. Returns the name that it had there.
pub(crate) fn remove(name: &str) -> Result<String> {
    let name = own_name(name)?;
    machines::remove(&queen_settings()?, &name)?;
    Ok(name)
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
    fn from(machine: Machine) -> Self {
        let url = machine.url().map(str::to_string);
        let has_token = machine.address.is_ok_and(|address| address.token.is_some());
        Self { name: machine.name, url, ssh: machine.ssh, has_token, source: machine.source }
    }
}

/// The names in the ssh configuration of machines that are not on the list
#[cfg(feature = "gui")]
pub(crate) fn unlisted_hosts() -> Result<Vec<String>> {
    Ok(unlisted(crate::ssh_hosts::ssh_hosts()?, &machines()?))
}

/// The `hosts` that are none of these machines
#[cfg(feature = "gui")]
fn unlisted(mut hosts: Vec<String>, machines: &[Machine]) -> Vec<String> {
    hosts.retain(|host| matches!(meant(machines, host), Ok(None)));
    hosts
}

/// The machines whose hives the queen and `rbee` use, of which this one is always one
pub(crate) fn list() -> Result<Vec<ListedMachine>> {
    Ok(machines()?.into_iter().map(ListedMachine::from).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_uninstall_names_each_other_program_of_the_installer() {
        let installer = std::str::from_utf8(INSTALLER).unwrap();
        let programs = installer.lines().find_map(|line| line.strip_prefix("BINARIES=\"")?.strip_suffix('"')).unwrap();
        let paths = UNINSTALL.lines().find_map(|line| line.strip_prefix("for path in ")?.strip_suffix("; do")).unwrap();
        let left: Vec<&str> = paths.split(' ').filter_map(|path| path.strip_prefix(".local/bin/")).collect();
        assert_eq!(left, programs.split(' ').filter(|program| *program != HIVE.program).collect::<Vec<_>>());
    }

    #[cfg(feature = "gui")]
    #[test]
    fn a_machine_that_is_listed_under_another_name_is_not_offered_again() {
        let machine = |name: &str, ssh: Option<&str>| Machine {
            name: name.into(),
            address: Ok(Address { url: "http://10.0.0.5:7835".into(), token: None }),
            ssh: ssh.map(str::to_string),
            source: MachineSource::File,
        };
        let listed = [machine("gpu", Some("gaming-pc")), machine("mac", None), machine(LOCALHOST, None)];
        let hosts = ["gaming-pc", "gpu", "mac", "localhost", "new-pc"].map(str::to_string);
        assert_eq!(unlisted(hosts.to_vec(), &listed), ["new-pc"]);
    }
}
