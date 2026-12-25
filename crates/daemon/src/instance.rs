//! The record that says where a daemon of this account runs, and its secret. A lock on the file says whether it is
//! true: the kernel drops it when the daemon ends, however it ends.

use crate::Daemon;
use anyhow::{bail, Context, Result};
use nix::errno::Errno;
use nix::fcntl::{fcntl, FcntlArg};
use nix::libc;
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions, Permissions};
use std::io::{ErrorKind, Read, Seek, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use url::Url;

/// Folder of the records, from the variables that `var` reads
pub fn state_dir(var: impl Fn(&str) -> Option<String>) -> Result<PathBuf> {
    if let Some(dir) = var("RBEE_STATE_DIR").filter(|dir| !dir.is_empty()) {
        return Ok(dir.into());
    }
    let home = var("HOME").map(PathBuf::from).or_else(std::env::home_dir);
    Ok(home.context("HOME is not set")?.join(".local/state/rbee"))
}

fn path(state_dir: &Path, daemon: &Daemon) -> PathBuf {
    state_dir.join(format!("{}.json", daemon.name))
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub port: u16,
    pub bind: IpAddr,
    pub version: String,
    pub token: Option<String>,
    /// Started by systemd
    pub supervised: bool,
}

impl Record {
    pub fn url(&self) -> String {
        local_url(self.bind, self.port)
    }
}

/// Address for programs on this machine of a daemon that listens on `bind`
pub fn local_url(bind: IpAddr, port: u16) -> String {
    let ip = match bind {
        IpAddr::V4(ip) if ip.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(ip) if ip.is_unspecified() => Ipv6Addr::LOCALHOST.into(),
        ip => ip,
    };
    format!("http://{}", SocketAddr::new(ip, port))
}

pub enum State {
    Stopped,
    /// It does not listen yet
    Starting {
        pid: i32,
    },
    Running {
        pid: i32,
        record: Record,
    },
}

/// What the daemon of this account does now
pub fn read(state_dir: &Path, daemon: &Daemon) -> Result<State> {
    let path = path(state_dir, daemon);
    let mut file = match File::open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(State::Stopped),
        Err(error) => return Err(error).with_context(|| path.display().to_string()),
    };
    let mut lock = whole_file();
    fcntl(file.as_raw_fd(), FcntlArg::F_GETLK(&mut lock))
        .with_context(|| format!("Could not ask for the lock on {}", path.display()))?;
    if lock.l_type == libc::F_UNLCK as libc::c_short {
        return Ok(State::Stopped);
    }
    let pid = lock.l_pid;
    let mut text = String::new();
    file.read_to_string(&mut text).with_context(|| path.display().to_string())?;
    Ok(match serde_json::from_str(&text) {
        Ok(record) => State::Running { pid, record },
        Err(_) => State::Starting { pid },
    })
}

fn whole_file() -> libc::flock {
    // SAFETY: a flock is a struct of numbers.
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    lock.l_type = libc::F_WRLCK as libc::c_short;
    lock.l_whence = libc::SEEK_SET as libc::c_short;
    lock
}

/// The claim of this process to be the daemon. It must not open the file a second time: closing that would drop the
/// lock.
pub struct Instance {
    file: File,
    path: PathBuf,
}

impl Instance {
    /// Fails when the daemon already runs.
    pub fn lock(state_dir: &Path, daemon: &Daemon) -> Result<Self> {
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
        match fcntl(file.as_raw_fd(), FcntlArg::F_SETLK(&whole_file())) {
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
    pub fn write(&mut self, record: &Record) -> Result<()> {
        let text = serde_json::to_string(record)?;
        let write = |file: &mut File| {
            file.set_len(0)?;
            file.rewind()?;
            file.write_all(text.as_bytes())
        };
        write(&mut self.file).with_context(|| self.path.display().to_string())
    }
}

/// Why this process can not be the daemon: another one is
#[derive(Debug)]
pub(crate) struct AlreadyRuns(String);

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
#[derive(Clone)]
pub struct Address {
    pub url: String,
    pub token: Option<String>,
}

/// The address of the daemon of this account. An error when it does not run.
pub fn local(state_dir: &Path, daemon: &Daemon) -> Result<Address> {
    match read(state_dir, daemon)? {
        State::Running { record, .. } => Ok(Address { url: record.url(), token: record.token }),
        State::Starting { .. } => bail!("The {} on this machine is still starting", daemon.name),
        State::Stopped => bail!("The {} does not run on this machine", daemon.name),
    }
}

/// The secrets to show to daemons of one kind: to the one of this account that of its record, to others `remote`
#[derive(Clone)]
pub struct Peers {
    pub state_dir: PathBuf,
    pub daemon: &'static Daemon,
    pub remote: Option<String>,
}

impl Peers {
    pub fn local(&self) -> Result<Address> {
        local(&self.state_dir, self.daemon)
    }

    pub fn token_for(&self, url: &str) -> Option<String> {
        match self.local() {
            Ok(local) if same_daemon(&local.url, url) => local.token,
            _ => self.remote.clone(),
        }
    }
}

/// Whether `url` is an address of the daemon that this machine reaches at `local`
fn same_daemon(local: &str, url: &str) -> bool {
    let (Ok(local), Ok(url)) = (Url::parse(local), Url::parse(url)) else { return false };
    let loopback = match url.host() {
        Some(url::Host::Domain(name)) => name == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    local.port_or_known_default() == url.port_or_known_default()
        && (loopback || local.host() == url.host())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HIVE, QUEEN};
    use std::process::{Command, Stdio};

    fn record(bind: &str) -> Record {
        Record {
            port: 7835,
            bind: bind.parse().unwrap(),
            version: "0.2.0".into(),
            token: Some("made-up".into()),
            supervised: false,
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
        let stale = serde_json::to_string(&Record { port: 1, ..record("127.0.0.1") }).unwrap();
        std::fs::write(&file, stale).unwrap();
        std::fs::set_permissions(&file, Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(read(dir.path(), &HIVE).unwrap(), State::Stopped));

        let mut other = Other::start(dir.path());
        let id = other.process.id() as i32;
        assert!(matches!(read(dir.path(), &HIVE).unwrap(), State::Starting { pid } if pid == id));
        let error = local(dir.path(), &HIVE).err().unwrap().to_string();
        assert_eq!(error, "The hive on this machine is still starting");
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);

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
    fn the_local_daemon_gets_its_own_secret_and_others_the_shared_one() {
        let dir = tempfile::tempdir().unwrap();
        let peers = Peers {
            state_dir: dir.path().into(),
            daemon: &HIVE,
            remote: Some("shared".into()),
        };
        let token = |url: &str| peers.token_for(url).unwrap();
        assert_eq!(token("http://127.0.0.1:7835"), "shared");

        let mut other = Other::start(dir.path());
        other.write();
        for url in ["http://127.0.0.1:7835", "http://localhost:7835/", "http://[::1]:7835"] {
            assert_eq!(token(url), "made-up", "{url}");
        }
        for url in ["http://localhost:7999", "http://10.0.0.5:7835", "http://gpu:7835", "gpu"] {
            assert_eq!(token(url), "shared", "{url}");
        }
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
