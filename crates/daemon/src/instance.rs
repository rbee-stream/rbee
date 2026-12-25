//! The record that says where a daemon of this account runs, and its secret. Two locks on the file say what is true of
//! it: the kernel drops them when the daemon ends, however it ends.

use crate::settings::{home, Others};
use crate::{Daemon, Settings};
use anyhow::{bail, Context, Result};
use nix::errno::Errno;
use nix::fcntl::{fcntl, FcntlArg};
use nix::libc;
use rbee_contract::{ErrorCode, JobError};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions, Permissions};
use std::io::{ErrorKind, Read, Seek, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Folder of the records, from the variables that `var` reads
pub fn state_dir(var: impl Fn(&str) -> Option<String>) -> Result<PathBuf> {
    if let Some(dir) = var("RBEE_STATE_DIR").filter(|dir| !dir.is_empty()) {
        return Ok(dir.into());
    }
    Ok(home(var)?.join(".local/state/rbee"))
}

fn path(state_dir: &Path, daemon: &Daemon) -> PathBuf {
    state_dir.join(format!("{}.json", daemon.name))
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// With the port on which it listens, also when it was told to take any
    #[serde(flatten)]
    pub settings: Settings,
    /// What its file alone gives, for one that systemd started: a command does not know the environment of the user
    /// manager, so only this can be compared. `None` when the file alone is refused.
    pub(crate) in_file: Option<Box<Settings>>,
    /// Its other settings
    pub(crate) others: Others,
    pub version: String,
    /// Started by systemd
    pub supervised: bool,
    /// Where its log is: a file, or the command that shows it. `None` when it runs in a terminal.
    pub log: Option<String>,
}

impl Record {
    pub fn url(&self) -> String {
        local_url(self.settings.bind, self.settings.port)
    }
}

/// Address for programs on this machine of a daemon that listens on `bind`
fn local_url(bind: IpAddr, port: u16) -> String {
    let ip = match bind {
        IpAddr::V4(ip) if ip.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(ip) if ip.is_unspecified() => Ipv6Addr::LOCALHOST.into(),
        ip => ip,
    };
    format!("http://{}", SocketAddr::new(ip, port))
}

pub enum State {
    Stopped,
    /// It is not ready for callers yet
    Starting {
        pid: i32,
    },
    Running {
        pid: i32,
        record: Record,
    },
}

impl State {
    /// Where programs of this machine reach the daemon. An error when it is not ready for them.
    pub fn address(self, daemon: &Daemon) -> Result<Address, JobError> {
        let name = daemon.name;
        let message = match self {
            Self::Running { record, .. } => {
                return Ok(Address { url: record.url(), token: record.settings.token });
            }
            Self::Starting { .. } => format!("The {name} on this machine is still starting"),
            Self::Stopped => format!("The {name} does not run on this machine. Start it with: rbee {name} start"),
        };
        Err(JobError::new(ErrorCode::Unavailable, message))
    }
}

/// What the daemon of this account does now
pub fn read(state_dir: &Path, daemon: &Daemon) -> Result<State> {
    let path = path(state_dir, daemon);
    let mut file = match File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(State::Stopped),
        Err(error) => return Err(error).with_context(|| path.display().to_string()),
    };
    let Some(pid) = holder(&file, &path, ALIVE)? else { return Ok(State::Stopped) };
    let Some(pid) = holder(&file, &path, READY)? else { return Ok(State::Starting { pid }) };
    let mut text = String::new();
    file.read_to_string(&mut text).with_context(|| path.display().to_string())?;
    Ok(match serde_json::from_str(&text) {
        Ok(record) => State::Running { pid, record },
        // It ended just now, and the next one starts.
        Err(_) => State::Starting { pid },
    })
}

/// The byte of the file that a daemon keeps locked while it lives
const ALIVE: libc::off_t = 0;
/// The byte that it also locks once the record is its own
const READY: libc::off_t = 1;

/// The process that has this byte locked, as the kernel tells it
fn holder(file: &File, path: &Path, byte: libc::off_t) -> Result<Option<i32>> {
    let mut lock = lock_of(byte);
    fcntl(file.as_raw_fd(), FcntlArg::F_GETLK(&mut lock))
        .with_context(|| format!("Could not ask for the lock on {}", path.display()))?;
    Ok((lock.l_type != libc::F_UNLCK as libc::c_short).then_some(lock.l_pid))
}

fn lock_of(byte: libc::off_t) -> libc::flock {
    // SAFETY: a flock is a struct of numbers.
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    lock.l_type = libc::F_WRLCK as libc::c_short;
    lock.l_whence = libc::SEEK_SET as libc::c_short;
    lock.l_start = byte;
    lock.l_len = 1;
    lock
}

/// The claim of this process to be the daemon. It must not open the file a second time: closing that would drop the
/// lock.
pub(crate) struct Instance {
    file: File,
    path: PathBuf,
}

impl Instance {
    /// Fails when the daemon already runs.
    pub(crate) fn lock(state_dir: &Path, daemon: &Daemon) -> Result<Self> {
        let path = path(state_dir, daemon);
        std::fs::create_dir_all(state_dir).with_context(|| state_dir.display().to_string())?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&path)
            .with_context(|| path.display().to_string())?;
        match fcntl(file.as_raw_fd(), FcntlArg::F_SETLK(&lock_of(ALIVE))) {
            Ok(_) => {}
            Err(Errno::EAGAIN | Errno::EACCES) => bail!(AlreadyRuns(already_runs(state_dir, daemon))),
            Err(error) => {
                return Err(error).with_context(|| format!("Could not lock {}", path.display()))
            }
        }
        file.set_len(0).with_context(|| path.display().to_string())?;
        file.set_permissions(Permissions::from_mode(0o600))
            .with_context(|| path.display().to_string())?;
        Ok(Self { file, path })
    }

    /// Say where the daemon listens. From now on others can use it.
    pub(crate) fn write(&mut self, record: &Record) -> Result<()> {
        let text = serde_json::to_string(record)?;
        let write = |file: &mut File| {
            file.set_len(0)?;
            file.rewind()?;
            file.write_all(text.as_bytes())
        };
        write(&mut self.file).with_context(|| self.path.display().to_string())?;
        fcntl(self.file.as_raw_fd(), FcntlArg::F_SETLK(&lock_of(READY)))
            .with_context(|| format!("Could not lock {}", self.path.display()))?;
        Ok(())
    }
}

/// Another process is the daemon
#[derive(Debug)]
pub(crate) struct AlreadyRuns(pub(crate) String);

impl std::fmt::Display for AlreadyRuns {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for AlreadyRuns {}

fn already_runs(state_dir: &Path, daemon: &Daemon) -> String {
    let program = daemon.program;
    match read(state_dir, daemon) {
        Ok(State::Running { pid, record }) => {
            format!("{program} already runs as process {pid} on {}", record.url())
        }
        Ok(State::Starting { pid }) => format!("{program} already starts as process {pid}"),
        _ => format!("{program} already runs"),
    }
}

/// Where a program can reach a daemon, and what it must show
#[derive(Clone, PartialEq)]
pub struct Address {
    pub url: String,
    pub token: Option<String>,
}

/// The address of the daemon of this account. An error when it does not run.
pub fn local(state_dir: &Path, daemon: &Daemon) -> Result<Address> {
    Ok(read(state_dir, daemon)?.address(daemon)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HIVE, QUEEN};
    use std::process::{Command, Stdio};

    fn record(bind: &str) -> Record {
        let other = crate::settings::Other { hash: "a hash".into(), from_environment: true };
        Record {
            settings: Settings {
                port: 7835,
                bind: bind.parse().unwrap(),
                token: Some("made-up".into()),
                allowed_origins: vec![],
                trusted_hosts: vec![],
            },
            in_file: None,
            others: [("HF_HOME".to_string(), other)].into(),
            version: "0.2.0".into(),
            supervised: false,
            log: None,
        }
    }

    /// Not a test but the other process that the tests need, because a process does not see its own locks. It locks
    /// the record, writes it when told to on stdin, and stays until stdin closes.
    #[test]
    fn a_daemon() {
        let Some(state_dir) = std::env::var_os("TEST_DAEMON_STATE_DIR") else { return };
        let mut instance = Instance::lock(Path::new(&state_dir), &HIVE).unwrap();
        println!("\nlocked");
        let mut line = String::new();
        while std::io::stdin().read_line(&mut line).unwrap() > 0 {
            instance.write(&record("0.0.0.0")).unwrap();
            println!("written");
        }
    }

    struct Other {
        process: std::process::Child,
        output: std::io::Lines<std::io::BufReader<std::process::ChildStdout>>,
    }

    impl Other {
        fn start(state_dir: &Path) -> Self {
            let mut process = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "instance::tests::a_daemon", "--nocapture"])
                .env("TEST_DAEMON_STATE_DIR", state_dir)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let output = std::io::BufReader::new(process.stdout.take().unwrap());
            let mut other = Self { process, output: std::io::BufRead::lines(output) };
            other.wait_for("locked");
            other
        }

        fn wait_for(&mut self, text: &str) {
            self.output.by_ref().find(|line| line.as_ref().unwrap() == text).unwrap().unwrap();
        }

        fn write(&mut self) {
            self.process.stdin.as_mut().unwrap().write_all(b"write\n").unwrap();
            self.wait_for("written");
        }
    }

    impl Drop for Other {
        fn drop(&mut self) {
            self.process.kill().unwrap();
            self.process.wait().unwrap();
        }
    }

    #[test]
    fn only_a_locked_record_counts() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("hive.json");
        assert!(matches!(read(dir.path(), &HIVE).unwrap(), State::Stopped));

        // Left by a daemon that was killed
        let stale = serde_json::to_string(&record("127.0.0.9")).unwrap();
        std::fs::write(&file, &stale).unwrap();
        std::fs::set_permissions(&file, Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(read(dir.path(), &HIVE).unwrap(), State::Stopped));

        let mut other = Other::start(dir.path());
        let id = other.process.id() as i32;
        assert!(matches!(read(dir.path(), &HIVE).unwrap(), State::Starting { pid } if pid == id));
        let error = local(dir.path(), &HIVE).err().unwrap().to_string();
        assert_eq!(error, "The hive on this machine is still starting");
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        // As in the moment before the next daemon empties it
        std::fs::write(&file, &stale).unwrap();
        assert!(matches!(read(dir.path(), &HIVE).unwrap(), State::Starting { pid } if pid == id));

        other.write();
        let State::Running { pid, record: found } = read(dir.path(), &HIVE).unwrap() else {
            panic!("not running")
        };
        assert!(pid == id && found == record("0.0.0.0"));
        assert!(matches!(read(dir.path(), &QUEEN).unwrap(), State::Stopped));

        let error = Instance::lock(dir.path(), &HIVE).err().unwrap().to_string();
        assert_eq!(error, format!("rbee-hive already runs as process {id} on http://127.0.0.1:7835"));

        drop(other);
        assert!(matches!(read(dir.path(), &HIVE).unwrap(), State::Stopped));
        assert!(Instance::lock(dir.path(), &HIVE).is_ok());
    }

    #[test]
    fn this_machine_is_listed_with_the_address_and_token_of_its_running_hive() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().display().to_string();
        let env = [("HOME", folder.as_str()), ("RBEE_STATE_DIR", &folder), ("RBEE_TOKEN", "of others")];
        let env = env.map(|(name, value)| (name.to_string(), value.to_string())).into();
        let queen = crate::Source::read(&QUEEN, env).unwrap();
        let local = || {
            let machines = crate::machines::load(&queen).unwrap();
            assert_eq!(machines.len(), 1);
            machines.into_iter().next().unwrap()
        };
        let reason = || local().address.err().unwrap().to_string();
        assert_eq!((local().name.as_str(), local().url()), ("localhost", None));
        assert_eq!(reason(), "The hive does not run on this machine. Start it with: rbee hive start");

        let mut other = Other::start(dir.path());
        assert_eq!(reason(), "The hive on this machine is still starting");
        other.write();
        let address = local().address.unwrap();
        assert_eq!((address.url.as_str(), address.token.as_deref()), ("http://127.0.0.1:7835", Some("made-up")));
        drop(other);
        assert_eq!(local().url(), None);
    }

    #[test]
    fn the_url_is_one_this_machine_can_reach() {
        for (bind, url) in [
            ("127.0.0.1", "http://127.0.0.1:7835"),
            ("0.0.0.0", "http://127.0.0.1:7835"),
            ("192.168.1.5", "http://192.168.1.5:7835"),
            ("::", "http://[::1]:7835"),
        ] {
            assert_eq!(record(bind).url(), url);
        }
    }

    #[test]
    fn the_folder_can_be_changed() {
        let home = |name: &str| (name == "HOME").then(|| "/home/u".to_string());
        assert_eq!(state_dir(home).unwrap(), Path::new("/home/u/.local/state/rbee"));
        assert_eq!(state_dir(|_| Some("/run/x".into())).unwrap(), Path::new("/run/x"));
    }
}
