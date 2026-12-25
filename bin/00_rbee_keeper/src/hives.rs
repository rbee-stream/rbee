//! The machines with a hive: the list as the user changes and reads it, and the commands for the hive of one. These are
//! the same for this machine and for others, where they run over ssh.

use anyhow::{bail, Context, Result};
use nix::sys::termios::{tcgetattr, tcsetattr, LocalFlags, SetArg};
use rbee_daemon::machines::{self, INSTALL, LOCALHOST};
use rbee_contract::MachineSource;
use rbee_daemon::{Machine, Shared, Source, Status, HIVE, QUEEN};
use rbee_jobs::ClientError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{stderr, stdin, BufRead, IsTerminal, Write};
use std::net::{IpAddr, SocketAddr};
use std::path::Path;

use crate::daemon;
use crate::job_client::hive_client;
use crate::target::{quote, ssh_hostname, Target};

/// The settings of the queen, which has the list of machines
pub(crate) fn queen_settings() -> Result<Source> {
    Source::read(&QUEEN, rbee_daemon::environment())
}

pub(crate) fn machines() -> Result<Vec<Machine>> {
    machines::load(&queen_settings()?)
}

/// The machine that the list calls `name`
fn listed(name: &str) -> Result<Option<Machine>> {
    Ok(machines()?.into_iter().find(|machine| machine.name == name))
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
#[derive(Debug, PartialEq)]
pub(crate) struct Running {
    pub(crate) url: String,
    /// With which a browser gets a token
    pub(crate) code: String,
    /// The file, or the command that shows it
    pub(crate) log: Option<String>,
}

/// Start the hive of a machine. Another machine is first made to listen for this one, and is on the list after that.
pub(crate) async fn start(name: &str) -> Result<Running> {
    if name == LOCALHOST {
        daemon::run(&HIVE, name, &Target::Local, &["start"]).await?;
        return running(name).await;
    }
    machines::check_change(&queen_settings()?, name)?;
    run_and_list(name, &["share"], "start").await
}

/// Start the hive of a machine again. `None` for one that is not on the list, so that its address is not known here.
pub(crate) async fn restart(name: &str) -> Result<Option<Running>> {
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

/// Returns what the hive said.
pub(crate) async fn stop(name: &str) -> Result<String> {
    Ok(daemon::run(&HIVE, name, &target(name)?, &["stop"]).await?.err)
}

pub(crate) async fn status(name: &str) -> Result<Status> {
    status_of(name).await?.with_context(|| daemon::not_installed(&HIVE, name))
}

/// `None` when the program is not there
pub(crate) async fn status_of(name: &str) -> Result<Option<Status>> {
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
pub(crate) async fn install(name: &str, binary: Option<&Path>) -> Result<String> {
    if name == LOCALHOST {
        bail!("Install the programs on this machine with: {INSTALL}");
    }
    let target = target(name)?;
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
    if status(name).await? != Status::Stopped {
        restart(name).await.with_context(|| format!("'{name}' has {version} now, but its hive is not back"))?;
    }
    Ok(version)
}

/// Prints what stays.
const UNINSTALL: &str = r#"rm -f "$HOME/.local/bin/rbee-hive" || exit 1
for path in .config/rbee .local/state/rbee .cache/rbee Library/Caches/rbee .config/systemd/user/rbee-hive.service; do
  if [ -e "$HOME/$path" ]; then echo "$HOME/$path"; fi
done"#;

/// Stop the hive of a machine, remove its program, and take the machine off the list. Returns the paths that stay there.
/// An error when there is a program that something else installed.
pub(crate) async fn uninstall(name: &str) -> Result<Vec<String>> {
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
            tracing::warn!("{place} on '{name}' does not work, so it could not stop a hive that runs there");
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

/// Put a machine on the list. Its token comes from stdin.
pub(crate) fn add(name: &str, url: &str, ssh: Option<String>) -> Result<()> {
    let token = read_token()?;
    let with = if token.is_some() { "with" } else { "without" };
    let changed = machines::add(&queen_settings()?, name, url, ssh, token)?;
    let done = if changed { "Changed" } else { "Added" };
    writeln!(stderr(), "{done} '{name}', {with} a token. `rbee status` tells whether the queen reaches it.")?;
    Ok(())
}

pub(crate) fn remove(name: &str) -> Result<()> {
    machines::remove(&queen_settings()?, name)?;
    writeln!(stderr(), "Removed '{name}'")?;
    Ok(())
}

pub(crate) fn list() -> Result<()> {
    let rows: Vec<Value> = machines()?.iter().map(row).collect();
    println!("{}", serde_json::to_string_pretty(&rows)?);
    Ok(())
}

/// A machine without its secret
fn row(machine: &Machine) -> Value {
    json!({
        "name": machine.name,
        "url": machine.url,
        "ssh": machine.ssh,
        "has_token": machine.token.is_some(),
        "source": machine.source,
    })
}

/// The first line of stdin; `None` when that is empty. At a terminal it asks, and does not show what is typed.
fn read_token() -> Result<Option<String>> {
    let input = stdin();
    if !input.is_terminal() {
        return first_line(input.lock());
    }
    write!(stderr(), "Token of the hive (empty when it has none): ")?;
    let shown = tcgetattr(&input)?;
    let mut hidden = shown.clone();
    hidden.local_flags.remove(LocalFlags::ECHO);
    tcsetattr(&input, SetArg::TCSAFLUSH, &hidden)?;
    let token = first_line(input.lock());
    tcsetattr(&input, SetArg::TCSAFLUSH, &shown)?;
    writeln!(stderr())?;
    token
}

fn first_line(mut input: impl BufRead) -> Result<Option<String>> {
    let mut line = String::new();
    input.read_line(&mut line).context("Could not read the token")?;
    Ok(Some(line.trim().to_string()).filter(|token| !token.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_one_line() {
        assert_eq!(first_line(&b" made-up \nmore"[..]).unwrap().as_deref(), Some("made-up"));
        assert_eq!(first_line(&b"\n"[..]).unwrap(), None);
        assert_eq!(first_line(&b""[..]).unwrap(), None);
    }

    #[test]
    fn the_list_tells_the_source_and_not_the_token() {
        let machine = Machine {
            name: "gpu".into(),
            url: Some("http://gpu:1".into()),
            ssh: None,
            token: Some("made-up".into()),
            source: MachineSource::Environment,
        };
        let expected = json!({
            "name": "gpu", "url": "http://gpu:1", "ssh": null, "has_token": true, "source": "environment"
        });
        assert_eq!(row(&machine), expected);
    }
}
