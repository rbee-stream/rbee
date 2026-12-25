//! The commands with which a daemon of this account is started, stopped and asked about, by its own program. When
//! systemd has a unit for it, only systemd starts and stops what it runs.

use crate::instance::{self, AlreadyRuns};
use crate::{Daemon, Record, Settings, Source, State};
use anyhow::{bail, Context, Result};
use nix::libc;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::ErrorKind;
use std::net::IpAddr;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Program, Output, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Exit code of `status` for a daemon that does not run
pub const STOPPED: i32 = 3;
/// Exit code of `start` when the daemon runs with other settings, and of `run` when it runs at all
pub const OTHER_SETTINGS: i32 = crate::serve::EXIT_ALREADY_RUNS;

const POLL: Duration = Duration::from_millis(50);
/// How long the kernel gets to end a killed process
const KILL_LIMIT: Duration = Duration::from_secs(10);
const LOG_LINES: usize = 20;

/// What a daemon can be told on its command line
#[derive(Debug, clap::Subcommand)]
pub enum Command {
    /// Run here until it is told to stop. The same as no command
    Run(RunArgs),
    #[command(flatten)]
    Control(Control),
}

#[derive(Debug, clap::Args)]
pub struct RunArgs {
    /// Port to listen on, instead of the one in the settings
    #[arg(short, long)]
    pub port: Option<u16>,
}

#[derive(Debug, clap::Subcommand)]
pub enum Control {
    /// Start it in the background, or with systemd when that has a unit for it
    Start,
    /// Stop it
    Stop,
    /// Stop it and start it with the settings of now
    Restart,
    /// Print whether and where it runs, as JSON. The exit code is 3 when it does not run
    Status,
}

/// What `status` prints
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Status {
    Running {
        pid: i32,
        /// Address for programs on its machine
        url: String,
        port: u16,
        bind: IpAddr,
        version: String,
        /// Started by systemd
        supervised: bool,
        /// Its log file, or the command that shows its log. `None` when it runs in a terminal
        log: Option<String>,
    },
    Starting {
        pid: i32,
    },
    Stopped,
}

impl From<State> for Status {
    fn from(state: State) -> Self {
        match state {
            State::Stopped => Self::Stopped,
            State::Starting { pid } => Self::Starting { pid },
            State::Running { pid, record } => Self::Running {
                pid,
                url: record.url(),
                port: record.settings.port,
                bind: record.settings.bind,
                version: record.version,
                supervised: record.supervised,
                log: record.log,
            },
        }
    }
}

/// Carries out a command and returns the exit code. `env` is the environment of the process, `version` that of the
/// program.
pub fn control(command: Control, daemon: &'static Daemon, env: HashMap<String, String>, version: &str) -> Result<i32> {
    let state_dir = instance::state_dir(|name| env.get(name).cloned())?;
    let process = Process { daemon, env, state_dir, version };
    match command {
        Control::Start => process.start()?,
        Control::Stop => {
            let _turn = process.turn()?;
            let did = if process.stop()? { "stopped" } else { "does not run" };
            eprintln!("{} {did}", daemon.program);
        }
        Control::Restart => process.restart()?,
        Control::Status => {
            let state = process.state()?;
            let code = if matches!(state, State::Stopped) { STOPPED } else { 0 };
            println!("{}", serde_json::to_string_pretty(&Status::from(state))?);
            return Ok(code);
        }
    }
    Ok(0)
}

/// The daemon of this account, seen from its own program
struct Process<'a> {
    daemon: &'static Daemon,
    env: HashMap<String, String>,
    state_dir: PathBuf,
    version: &'a str,
}

/// How this program started the daemon
enum Started {
    Detached(Child),
    Unit,
}

impl Process<'_> {
    fn state(&self) -> Result<State> {
        instance::read(&self.state_dir, self.daemon)
    }

    /// Lets only one command at a time start and stop the daemon.
    fn turn(&self) -> Result<File> {
        take_turn(&self.state_dir, self.daemon)
    }

    fn start(&self) -> Result<()> {
        let unit = has_unit(self.daemon, &self.env)?;
        let next = settings_for(self.daemon, &self.env, unit)?;
        let _turn = self.turn()?;
        self.start_with(unit, &next)
    }

    fn restart(&self) -> Result<()> {
        // Nothing is stopped when the next one could not start.
        let unit = has_unit(self.daemon, &self.env)?;
        let next = settings_for(self.daemon, &self.env, unit)?;
        let _turn = self.turn()?;
        self.stop()?;
        self.start_with(unit, &next)
    }

    /// `next` is from [`settings_for`].
    fn start_with(&self, unit: bool, (source, settings): &(Source, Settings)) -> Result<()> {
        let program = self.daemon.program;
        let late = Instant::now() + self.daemon.start_limit;
        let mut started = None;
        let (pid, record) = loop {
            // Asked before the state, so that one that got ready and then ended does not count as failed.
            let ended = match &mut started {
                Some(Started::Detached(child)) => child.try_wait()?.is_some(),
                Some(Started::Unit) => !unit_is_active(self.daemon)?,
                None => false,
            };
            match self.state()? {
                State::Running { pid, record } => break (pid, record),
                State::Stopped if started.is_none() => {
                    started = Some(if unit { self.start_unit()? } else { self.start_detached()? });
                    continue;
                }
                State::Stopped if ended => {
                    let log = self.last_log(unit);
                    // systemd would try again and again.
                    if let Some(started) = started {
                        self.give_up(started)?;
                    }
                    bail!("{program} ended at its start. {log}");
                }
                _ => {}
            }
            if Instant::now() > late {
                let log = self.last_log(unit);
                if let Some(started) = started {
                    self.give_up(started)?;
                }
                bail!("{program} is not ready after {} s. {log}", self.daemon.start_limit.as_secs_f32());
            }
            sleep(POLL);
        };
        let mut other = differences(&record, settings, self.version);
        other.extend(source.changed(self.daemon, &record.others));
        if !other.is_empty() {
            bail!(AlreadyRuns(format!(
                "{program} already runs as process {pid} on {}, but not with the {} it would get now. To change that: \
                 {program} restart",
                record.url(),
                other.join(" and ")
            )));
        }
        let already = if started.is_none() { "already " } else { "" };
        let log = record.log.as_ref().map(|log| format!("\nIts log: {log}")).unwrap_or_default();
        eprintln!("{program} {already}runs on {} as process {pid}{log}", record.url());
        Ok(())
    }

    fn start_unit(&self) -> Result<Started> {
        systemctl(&["start", &self.daemon.unit()])?;
        Ok(Started::Unit)
    }

    /// Start `run` in a session of its own, so that it stays when the terminal closes.
    fn start_detached(&self) -> Result<Started> {
        let path = self.daemon.log_file(&self.state_dir);
        let open = || {
            match std::fs::rename(&path, path.with_added_extension("old")) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            // It gets the pairing code of a hive.
            OpenOptions::new().append(true).create(true).mode(0o600).open(&path)
        };
        let log = open().with_context(|| path.display().to_string())?;
        let mut program = Program::new(std::env::current_exe()?);
        program.arg("run").stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log);
        // SAFETY: setsid is one system call, which is allowed between fork and exec.
        unsafe { program.pre_exec(|| Ok(nix::unistd::setsid().map(drop)?)) };
        let child = program.spawn().with_context(|| format!("Could not start {}", self.daemon.program))?;
        Ok(Started::Detached(child))
    }

    /// End a daemon that did not get ready, also when systemd is about to start it again.
    fn give_up(&self, started: Started) -> Result<()> {
        match started {
            Started::Unit => systemctl(&["stop", &self.daemon.unit()])?,
            Started::Detached(mut child) => {
                child.kill()?;
                child.wait()?;
            }
        }
        Ok(())
    }

    fn last_log(&self, unit: bool) -> String {
        let (place, text) = if unit {
            let unit = self.daemon.unit();
            let lines = LOG_LINES.to_string();
            let journal = ["--user", "-u", &unit, "-n", &lines, "--no-pager", "-o", "cat"];
            let text = Program::new("journalctl").args(journal).output().map(|output| output.stdout);
            (format!("journalctl --user -u {unit}"), text)
        } else {
            let path = self.daemon.log_file(&self.state_dir);
            (path.display().to_string(), std::fs::read(&path))
        };
        let text = text.map(|text| String::from_utf8_lossy(&text).into_owned());
        let lines = match &text {
            Ok(text) => last_lines(text),
            Err(error) => format!("Could not read it: {error}"),
        };
        format!("The end of its log ({place}):\n{lines}")
    }

    /// Returns whether there was something to stop.
    fn stop(&self) -> Result<bool> {
        let state = self.state()?;
        let supervised = matches!(&state, State::Running { record, .. } if record.supervised);
        // One that is not ready can be of systemd too, and one that does not run can be about to be started again.
        if (supervised || !matches!(state, State::Running { .. }))
            && !in_other_folder(&self.env)?
            && has_unit(self.daemon, &self.env)?
        {
            systemctl(&["stop", &self.daemon.unit()])?;
        }
        let Some(pid) = self.pid()? else { return Ok(!matches!(state, State::Stopped)) };
        if supervised {
            let (program, unit) = (self.daemon.program, self.daemon.unit());
            bail!("systemd runs {program} as process {pid}, but not as {unit}. Stop it there: systemctl status {pid}");
        }
        self.end(pid)?;
        Ok(true)
    }

    /// The process that is the daemon now
    fn pid(&self) -> Result<Option<i32>> {
        Ok(match self.state()? {
            State::Stopped => None,
            State::Starting { pid } | State::Running { pid, .. } => Some(pid),
        })
    }

    /// Tell the process to stop, and kill it when it does not.
    fn end(&self, pid: i32) -> Result<()> {
        let program = self.daemon.program;
        // What the kernel tells for one in another container or on another machine. A signal would go elsewhere.
        if pid <= 0 {
            bail!("{program} runs where this program can not stop it, as in another container");
        }
        let failed = || format!("Could not stop {program}, process {pid}");
        let Some(process) = Handle::open(pid).with_context(failed)? else { return Ok(()) };
        // It still has the lock, so the handle is for the daemon and not for a later process with its number.
        if self.pid()? != Some(pid) {
            return Ok(());
        }
        process.signal(libc::SIGTERM).with_context(failed)?;
        if self.ends(pid, self.daemon.stop_limit)? {
            return Ok(());
        }
        eprintln!("{program} did not stop in {} s and is killed", self.daemon.stop_limit.as_secs_f32());
        process.signal(libc::SIGKILL).with_context(failed)?;
        if !self.ends(pid, KILL_LIMIT)? {
            bail!("{program} still runs as process {pid}, although it was killed");
        }
        Ok(())
    }

    /// Whether the process gives up the lock within `limit`
    fn ends(&self, pid: i32, limit: Duration) -> Result<bool> {
        let late = Instant::now() + limit;
        while self.pid()? == Some(pid) {
            if Instant::now() > late {
                return Ok(false);
            }
            sleep(POLL);
        }
        Ok(true)
    }
}

/// Waits until no other command starts or stops the daemon, or changes its settings.
pub(crate) fn take_turn(state_dir: &Path, daemon: &Daemon) -> Result<File> {
    let path = state_dir.join(format!("{}.turn", daemon.name));
    let take = || {
        std::fs::create_dir_all(state_dir)?;
        let file = File::create(&path)?;
        file.lock()?;
        std::io::Result::Ok(file)
    };
    take().with_context(|| format!("Could not lock {}", path.display()))
}

/// Whether `env` names a state folder of its own. The daemon there is not the one of the unit, which records itself in
/// the usual folder.
fn in_other_folder(env: &HashMap<String, String>) -> Result<bool> {
    let usual = instance::state_dir(|name| env.get(name).filter(|_| name != "RBEE_STATE_DIR").cloned())?;
    Ok(instance::state_dir(|name| env.get(name).cloned())? != usual)
}

/// The settings that the daemon gets when it is started now, with its unit or without. An error when the unit would not
/// get those of `env`.
pub(crate) fn settings_for(
    daemon: &'static Daemon,
    env: &HashMap<String, String>,
    unit: bool,
) -> Result<(Source, Settings)> {
    let source = Source::read(daemon, env.clone())?;
    if unit {
        let without = |names: &str| format!("systemd starts {} without the {names} of this command", daemon.unit());
        let names = source.only_in_environment().join(", ");
        if !names.is_empty() {
            bail!("{}. Put {names} in {} or unset it", without(&names), source.path.display());
        }
        if in_other_folder(env)? {
            bail!("{}. Unset it", without("RBEE_STATE_DIR"));
        }
    }
    let settings = Settings::read(daemon, &source, None)?;
    Ok((source, settings))
}

/// What is not the same in the version and the [`Settings`] of the running daemon and one that would start now
fn differences(record: &Record, settings: &Settings, version: &str) -> Vec<&'static str> {
    let now = record.in_file.as_deref().unwrap_or(&record.settings);
    let differs = [
        ("version", record.version != version),
        // 0 is any port.
        ("port", settings.port != 0 && now.port != settings.port),
        ("address", now.bind != settings.bind),
        ("secret", now.token != settings.token),
        ("allowed origins", now.allowed_origins != settings.allowed_origins),
        ("trusted hosts", now.trusted_hosts != settings.trusted_hosts),
    ];
    differs.into_iter().filter(|(_, differs)| *differs).map(|(name, _)| name).collect()
}

fn last_lines(text: &str) -> String {
    let lines: Vec<&str> = text.trim_end().lines().collect();
    lines[lines.len().saturating_sub(LOG_LINES)..].join("\n")
}

/// Whether systemd has a user unit for the daemon. An error when there is one, but systemd can not be asked.
pub(crate) fn has_unit(daemon: &Daemon, env: &HashMap<String, String>) -> Result<bool> {
    let unit = daemon.unit();
    let Some(answer) = ask_systemctl(&["cat", &unit])? else { return Ok(false) };
    if answer.status.success() {
        return Ok(true);
    }
    // Without a session systemctl can not tell, also on machines that do not use systemd.
    let own = env.get("HOME").map(|home| Path::new(home).join(".config"));
    let shared = ["/etc", "/usr/local/lib", "/usr/lib"].map(PathBuf::from);
    let folders = own.into_iter().chain(shared);
    let found = folders.map(|folder| folder.join("systemd/user").join(&unit)).find(|path| path.exists());
    match found {
        Some(path) => bail!("{} runs with {}, but: {}", daemon.program, path.display(), text(&answer.stderr)),
        None => Ok(false),
    }
}

fn unit_is_active(daemon: &Daemon) -> Result<bool> {
    let answer = ask_systemctl(&["is-active", &daemon.unit()])?;
    Ok(answer.is_some_and(|answer| text(&answer.stdout) == "active"))
}

fn systemctl(args: &[&str]) -> Result<()> {
    let answer = ask_systemctl(args)?.context("There is no systemctl")?;
    if !answer.status.success() {
        bail!("systemctl --user {} failed: {}", args.join(" "), text(&answer.stderr));
    }
    Ok(())
}

/// The answer of the systemd of this account, `None` on a machine without it
fn ask_systemctl(args: &[&str]) -> Result<Option<Output>> {
    match Program::new("systemctl").arg("--user").args(args).stdin(Stdio::null()).output() {
        Ok(output) => Ok(Some(output)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).context("Could not run systemctl"),
    }
}

fn text(output: &[u8]) -> String {
    String::from_utf8_lossy(output).trim().to_string()
}

/// A process, and never a later one with the same number
#[cfg(target_os = "linux")]
struct Handle(std::os::fd::OwnedFd);

#[cfg(target_os = "linux")]
impl Handle {
    /// `None` when there is no such process
    fn open(pid: i32) -> std::io::Result<Option<Self>> {
        use std::os::fd::FromRawFd;
        // SAFETY: the call takes two numbers and returns a new file descriptor, which nobody else has.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        match fd {
            // SAFETY: as above, this is its only owner.
            0.. => Ok(Some(Self(unsafe { std::os::fd::OwnedFd::from_raw_fd(fd as i32) }))),
            _ => none_if_gone(std::io::Error::last_os_error()),
        }
    }

    /// A process that has ended needs no signal.
    fn signal(&self, signal: i32) -> std::io::Result<()> {
        use std::os::fd::AsRawFd;
        let no_info = std::ptr::null::<libc::siginfo_t>();
        // SAFETY: the file descriptor is open, and no information goes with the signal.
        let sent = unsafe { libc::syscall(libc::SYS_pidfd_send_signal, self.0.as_raw_fd(), signal, no_info, 0) };
        if sent == 0 {
            return Ok(());
        }
        none_if_gone::<()>(std::io::Error::last_os_error()).map(drop)
    }
}

/// This system has no handles for processes. Between the check of the lock and the signal are only microseconds.
#[cfg(not(target_os = "linux"))]
struct Handle(i32);

#[cfg(not(target_os = "linux"))]
impl Handle {
    fn open(pid: i32) -> std::io::Result<Option<Self>> {
        Ok(Some(Self(pid)))
    }

    /// A process that has ended needs no signal.
    fn signal(&self, signal: i32) -> std::io::Result<()> {
        // SAFETY: the number is of one process, because it is above 0.
        if unsafe { libc::kill(self.0, signal) } == 0 {
            return Ok(());
        }
        none_if_gone::<()>(std::io::Error::last_os_error()).map(drop)
    }
}

fn none_if_gone<T>(error: std::io::Error) -> std::io::Result<Option<T>> {
    match error.raw_os_error() {
        Some(libc::ESRCH) => Ok(None),
        _ => Err(error),
    }
}
