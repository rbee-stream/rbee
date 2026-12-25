//! start, stop, restart and status with real processes. systemctl and journalctl are scripts first on PATH.

use rbee_daemon::Status;
use std::fs::Permissions;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

/// Knows a unit when the home folder has the file `unit`, and runs it as systemd does. The file `manager` has the
/// environment that systemd gives to all units.
const SYSTEMCTL: &str = r#"#!/bin/sh
echo "$2" >> "$HOME/asked"
[ -e "$HOME/no-session" ] && { echo "Failed to connect to bus: No medium found" >&2; exit 1; }
pid="$(cat "$HOME/pid" 2>/dev/null)"
runs() { [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null; }
case "$1 $2 $3" in
  "--user cat rbee-tiny.service") [ -e "$HOME/unit" ] || { echo "No files found for $3." >&2; exit 1; } ;;
  "--user start rbee-tiny.service")
    rm -f "$HOME/pid"
    env -i HOME="$HOME" TINY="$(cat "$HOME/unit")" $(cat "$HOME/manager" 2>/dev/null) sh -c 'echo $$ > "$HOME/pid"; SYSTEMD_EXEC_PID=$$ exec "$0" run' \
      "$TINY_PROGRAM" < /dev/null > "$HOME/journal" 2>&1 &
    while [ ! -s "$HOME/pid" ]; do sleep 0.01; done ;;
  "--user stop rbee-tiny.service") if runs; then kill "$pid"; while runs; do sleep 0.01; done; fi ;;
  "--user is-active rbee-tiny.service") if runs; then echo active; else echo activating; exit 3; fi ;;
  *) echo "unexpected: $*" >&2; exit 1 ;;
esac
"#;
const JOURNALCTL: &str = "#!/bin/sh\ncat \"$HOME/journal\"\n";

fn program() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    let mut paths = test.ancestors().map(|folder| folder.join("examples/tiny_daemon"));
    paths.find(|path| path.is_file()).expect("cargo test builds the examples")
}

/// An account with its own home folder, whose path has a space
struct Account {
    folder: tempfile::TempDir,
}

impl Account {
    fn new() -> Self {
        let account = Self { folder: tempfile::tempdir().unwrap() };
        std::fs::create_dir_all(account.path(".config/rbee")).unwrap();
        std::fs::create_dir_all(account.path("bin")).unwrap();
        for (name, text) in [("systemctl", SYSTEMCTL), ("journalctl", JOURNALCTL)] {
            account.write(&format!("bin/{name}"), text);
            std::fs::set_permissions(account.path(&format!("bin/{name}")), Permissions::from_mode(0o755)).unwrap();
        }
        account
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join("my home").join(name)
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.path(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap_or_default()
    }

    fn command(&self, args: &[&str], env: &[(&str, &str)]) -> Command {
        let mut command = Command::new(program());
        command.args(args).env_clear().env("HOME", self.path("")).env("TINY_PROGRAM", program());
        command.env("PATH", format!("{}:/usr/bin:/bin", self.path("bin").display())).envs(env.iter().copied());
        command
    }

    /// Exit code and what it says
    fn tiny(&self, args: &[&str], env: &[(&str, &str)]) -> (i32, String) {
        let Output { status, stderr, .. } = self.command(args, env).stdin(Stdio::null()).output().unwrap();
        (status.code().unwrap(), String::from_utf8(stderr).unwrap())
    }

    fn status(&self) -> (i32, Status) {
        let Output { status, stdout, .. } = self.command(&["status"], &[]).output().unwrap();
        (status.code().unwrap(), serde_json::from_slice(&stdout).unwrap())
    }

    /// Process, port, and whether systemd runs it
    fn running(&self) -> (i32, u16, bool) {
        match self.status() {
            (0, Status::Running { pid, port, supervised, .. }) => (pid, port, supervised),
            other => panic!("{other:?}"),
        }
    }

    /// Run it as in a terminal, until the record or only the lock is there.
    fn run(&self, env: &[(&str, &str)]) -> Child {
        let child = self.command(&["run"], env).stderr(Stdio::null()).spawn().unwrap();
        let pauses = env.contains(&("TINY", "pauses"));
        let late = Instant::now() + Duration::from_secs(10);
        loop {
            match self.status().1 {
                Status::Running { .. } => break,
                Status::Starting { .. } if pauses => break,
                _ => assert!(Instant::now() < late, "it does not start"),
            }
        }
        child
    }
}

impl Drop for Account {
    fn drop(&mut self) {
        self.tiny(&["stop"], &[]);
    }
}

fn exists(pid: i32) -> bool {
    std::path::Path::new(&format!("/proc/{pid}")).exists()
}

#[test]
fn it_starts_once_and_stops() {
    let account = Account::new();
    assert_eq!(account.status(), (3, Status::Stopped));
    let (code, said) = account.tiny(&["stop"], &[]);
    assert_eq!((code, said.trim()), (0, "tiny_daemon does not run"));

    account.write(".config/rbee/tiny.env", "TINY_TOKEN=made-up\n");
    let (code, said) = account.tiny(&["start"], &[]);
    assert_eq!(code, 0, "{said}");
    let (pid, port, supervised) = account.running();
    assert!(!supervised && said.contains(&format!("runs on http://127.0.0.1:{port} as process {pid}")), "{said}");
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());

    // It has a session of its own.
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let session = stat.rsplit(") ").next().unwrap().split(' ').nth(3).unwrap().to_string();
    assert_eq!(session, pid.to_string());

    let printed = account.command(&["status"], &[]).output().unwrap().stdout;
    let printed = String::from_utf8(printed).unwrap();
    assert!(!printed.contains("made-up"), "{printed}");
    let log = account.path(".local/state/rbee/tiny.log");
    let (_, Status::Running { log: Some(place), .. }) = account.status() else { panic!("{printed}") };
    assert_eq!(place, log.display().to_string());
    assert_eq!(std::fs::metadata(log).unwrap().permissions().mode() & 0o777, 0o600);

    let (code, said) = account.tiny(&["start"], &[]);
    assert!(code == 0 && said.contains("already runs"), "{said}");
    assert_eq!(account.tiny(&["run"], &[]).0, 4);
    assert_eq!(account.running().0, pid);

    assert_eq!(account.tiny(&["stop"], &[]).0, 0);
    assert!(!exists(pid));
    assert_eq!(account.status().0, 3);
    // There was no unit, so systemd was only asked for one.
    assert!(account.read("asked").lines().all(|asked| asked == "cat"));
}

#[test]
fn two_starts_at_once_give_one_daemon() {
    let account = Account::new();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| assert_eq!(account.tiny(&["start"], &[]).0, 0));
        }
    });
    let log = account.path(".local/state/rbee/tiny.log");
    assert!(log.exists() && !log.with_extension("log.old").exists());
}

#[test]
fn changed_settings_need_a_restart() {
    let account = Account::new();
    assert_eq!(account.tiny(&["start"], &[]).0, 0);
    let (pid, port, _) = account.running();
    for (settings, what) in [
        ("TINY_TOKEN=made-up", "the secret it"),
        ("RBEE_BIND_ADDR=127.0.0.2", "the address it"),
        ("RBEE_ALLOWED_ORIGINS=https://a.example", "the allowed origins it"),
        ("TINY_PORT=1\nRBEE_TRUSTED_HOSTS=a.example", "the port and trusted hosts it"),
    ] {
        account.write(".config/rbee/tiny.env", settings);
        let (code, said) = account.tiny(&["start"], &[]);
        assert!(code == 4 && said.contains(what) && said.contains("tiny_daemon restart"), "{said}");
        assert!(!said.contains("made-up"), "{said}");
    }
    // One that another version of the program started
    let record = account.read(".local/state/rbee/tiny.json");
    let version = format!("\"version\":\"{}\"", env!("CARGO_PKG_VERSION"));
    account.write(".local/state/rbee/tiny.json", &record.replace(&version, "\"version\":\"0.0.1\""));
    let (code, said) = account.tiny(&["start"], &[("RBEE_TRUSTED_HOSTS", "")]);
    assert!(code == 4 && said.contains("version"), "{said}");
    account.write(".local/state/rbee/tiny.json", &record);

    // Nothing is stopped for settings that are wrong.
    account.write(".config/rbee/tiny.env", "RBEE_BIND_ADDR=0.0.0.0");
    assert_eq!(account.tiny(&["restart"], &[]).0, 1);
    assert_eq!(account.running(), (pid, port, false));

    account.write(".config/rbee/tiny.env", "RBEE_BIND_ADDR=127.0.0.2");
    assert_eq!(account.tiny(&["restart"], &[]).0, 0);
    let (0, Status::Running { url, .. }) = account.status() else { panic!("not running") };
    assert!(url.starts_with("http://127.0.0.2:"), "{url}");
    assert!(!exists(pid));
    assert_eq!(account.tiny(&["start"], &[]).0, 0);
}

/// Waits until this process waits for a lock.
#[cfg(target_os = "linux")]
fn until_it_waits(process: &mut Child) {
    let late = Instant::now() + Duration::from_secs(10);
    let pid = process.id().to_string();
    // 1: -> FLOCK ADVISORY WRITE <pid> ...
    let waits = |line: &str| line.contains("->") && line.split_whitespace().any(|word| word == pid);
    while !std::fs::read_to_string("/proc/locks").unwrap().lines().any(waits) {
        assert!(process.try_wait().unwrap().is_none() && Instant::now() < late, "it does not wait");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_command_that_waits_for_its_turn_uses_the_settings_of_after_it() {
    let account = Account::new();
    assert_eq!(account.tiny(&["start"], &[]).0, 0);
    for (command, bind, expected) in [("restart", "127.0.0.2", 0), ("start", "127.0.0.3", 4)] {
        let turn = std::fs::File::create(account.path(".local/state/rbee/tiny.turn")).unwrap();
        turn.lock().unwrap();
        let mut waiting = account.command(&[command], &[]).stderr(Stdio::piped()).spawn().unwrap();
        until_it_waits(&mut waiting);
        account.write(".config/rbee/tiny.env", &format!("RBEE_BIND_ADDR={bind}\n"));
        drop(turn);
        let Output { status, stderr, .. } = waiting.wait_with_output().unwrap();
        assert_eq!(status.code(), Some(expected), "{command}: {}", String::from_utf8_lossy(&stderr));
    }
}

#[test]
fn every_setting_that_changed_is_named() {
    let account = Account::new();
    let set = |text: &str| account.write(".config/rbee/tiny.env", text);
    set("TINY_EXTRA=made-up\nTINY_LIST=a\n");
    assert_eq!(account.tiny(&["start"], &[("TINY_LIST", "of-the-shell"), ("RUST_LOG", "debug")]).0, 0);
    assert!(!account.read(".local/state/rbee/tiny.json").contains("made-up"));
    let start = |env: &[(&str, &str)], named: &str| {
        let (code, said) = account.tiny(&["start"], env);
        assert!(code == 4 && said.contains(&format!("not with the {named} it would get now")), "{said}");
        assert!(!said.contains("made-up"), "{said}");
    };
    let list = [("TINY_LIST", "of-the-shell")];
    assert_eq!(account.tiny(&["start"], &list).0, 0);
    // Shells differ in this one.
    assert_eq!(account.tiny(&["start"], &[list[0], ("RUST_LOG", "trace")]).0, 0);
    start(&[], "TINY_LIST");
    start(&[list[0], ("TINY_EXTRA", "other")], "TINY_EXTRA");
    set("RUST_LOG=debug\nTINY_TOKEN=made-up");
    start(&list, "secret and TINY_EXTRA and RUST_LOG");

    // A value that only the shell of the first start had
    set("");
    assert_eq!(account.tiny(&["restart"], &[("TINY_EXTRA", "made-up"), list[0]]).0, 0);
    let (code, said) = account.tiny(&["start"], &[]);
    assert_eq!(code, 0, "{said}");
    start(&[("TINY_EXTRA", "other")], "TINY_EXTRA");
    set("TINY_EXTRA=other\nTINY_LIST=a\n");
    start(&[], "TINY_EXTRA and TINY_LIST");

    // A list that the daemon reads again needs no restart, unless its environment has one.
    set("TINY_EXTRA=made-up\nTINY_LIST=a\n");
    assert_eq!(account.tiny(&["restart"], &[]).0, 0);
    set("TINY_EXTRA=made-up\nTINY_LIST=b\n");
    assert_eq!(account.tiny(&["start"], &[]).0, 0);
    for list in ["a", "b", "c"] {
        start(&[("TINY_LIST", list)], "TINY_LIST");
    }
    // One that is gone from the file
    set("");
    start(&[], "TINY_EXTRA");
}

#[test]
fn what_systemd_gives_to_a_unit_is_not_a_change() {
    let account = Account::new();
    account.write("unit", "");
    account.write("manager", "TINY_EXTRA=made-up TINY_LIST=a");
    for command in ["start", "start", "restart"] {
        let (code, said) = account.tiny(&[command], &[]);
        assert_eq!(code, 0, "{said}");
    }
    // Neither are those that say where it is and who may call it.
    let foreign = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = foreign.local_addr().unwrap().port();
    drop(foreign);
    account.write(
        "manager",
        &format!(
            "TINY_PORT={port} RBEE_BIND_ADDR=127.0.0.2 TINY_TOKEN=made-up RBEE_ALLOWED_ORIGINS=https://a.example \
             RBEE_TRUSTED_HOSTS=a.example"
        ),
    );
    for command in ["restart", "start", "restart"] {
        let (code, said) = account.tiny(&[command], &[]);
        assert_eq!(code, 0, "{said}");
        assert_eq!(account.running().1, port);
    }
    account.write(".config/rbee/tiny.env", "TINY_TOKEN=other\nRBEE_TRUSTED_HOSTS=b.example\n");
    let (code, said) = account.tiny(&["start"], &[]);
    assert!(code == 4 && said.contains("not with the secret and trusted hosts it would get now"), "{said}");

    account.write("manager", "TINY_EXTRA=made-up TINY_LIST=a");
    account.write(".config/rbee/tiny.env", "");
    assert_eq!(account.tiny(&["restart"], &[]).0, 0);
    account.write(".config/rbee/tiny.env", "TINY_EXTRA=other\n");
    let (code, said) = account.tiny(&["start"], &[]);
    assert!(code == 4 && said.contains("not with the TINY_EXTRA it would get now"), "{said}");
    assert_eq!(account.tiny(&["restart"], &[]).0, 0);
    assert_eq!(account.tiny(&["start"], &[]).0, 0);
}

#[test]
fn one_that_ends_or_hangs_at_its_start_shows_the_end_of_its_log() {
    let account = Account::new();
    let (code, said) = account.tiny(&["start"], &[("TINY", "fails")]);
    assert_eq!(code, 1);
    assert!(said.contains("ended at its start") && said.contains("tiny.log"), "{said}");
    assert!(said.contains("\nline 11\n") && said.ends_with("line 30\n") && !said.contains("line 10\n"), "{said}");

    // Another program has its port.
    let foreign = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = foreign.local_addr().unwrap().port().to_string();
    let (code, said) = account.tiny(&["start"], &[("TINY_PORT", &port)]);
    assert!(code == 1 && said.contains(&format!("Could not listen on 127.0.0.1:{port}")), "{said}");
    assert_eq!(account.status().0, 3);

    let (code, said) = account.tiny(&["start"], &[("TINY", "pauses")]);
    assert!(code == 1 && said.contains("is not ready after 2 s"), "{said}");
    assert_eq!(account.status().0, 3);
}

#[test]
fn one_that_does_not_listen_to_the_signal_is_killed() {
    let account = Account::new();
    assert_eq!(account.tiny(&["start"], &[("TINY", "deaf")]).0, 0);
    let pid = account.running().0;
    let (code, said) = account.tiny(&["stop"], &[]);
    assert!(code == 0 && said.contains("did not stop in 1 s and is killed"), "{said}");
    assert!(!exists(pid));
}

#[test]
fn only_the_process_with_the_lock_gets_a_signal() {
    let account = Account::new();
    let mut bystander = Command::new("sleep").arg("60").spawn().unwrap();
    let state = ".local/state/rbee/tiny.json";

    // Killed, so its record stays. Now other processes can have its number.
    let mut killed = account.run(&[]);
    killed.kill().unwrap();
    killed.wait().unwrap();
    let old = account.read(state).replacen('{', &format!("{{\"pid\":{},", bystander.id()), 1);
    account.write(state, &old);
    assert_eq!(account.status().0, 3);
    assert_eq!(account.tiny(&["stop"], &[]).0, 0);

    // The next one has the lock and did not write its record yet.
    let mut paused = account.run(&[("TINY", "pauses")]);
    account.write(state, &old);
    assert_eq!(account.status(), (0, Status::Starting { pid: paused.id() as i32 }));
    let stop = std::thread::spawn({
        let mut stop = account.command(&["stop"], &[]);
        move || stop.output().unwrap()
    });
    use std::os::unix::process::ExitStatusExt;
    assert_eq!(paused.wait().unwrap().signal(), Some(15));
    assert_eq!(stop.join().unwrap().status.code(), Some(0));

    assert_eq!(bystander.try_wait().unwrap(), None);
    bystander.kill().unwrap();
    bystander.wait().unwrap();
}

#[test]
fn a_unit_starts_and_stops_through_systemd_only() {
    let account = Account::new();
    account.write("unit", "");
    let asked = |account: &Account| {
        let asked = account.read("asked").lines().filter(|asked| !matches!(*asked, "cat" | "is-active")).collect::<Vec<_>>().join(" ");
        account.write("asked", "");
        asked
    };
    let (code, said) = account.tiny(&["start"], &[]);
    assert!(code == 0 && said.contains("Its log: journalctl --user -u rbee-tiny.service"), "{said}");
    let (first, _, supervised) = account.running();
    assert!(supervised && account.read("pid").trim() == first.to_string());
    assert!(!account.path(".local/state/rbee/tiny.log").exists());
    assert_eq!(account.tiny(&["start"], &[]).0, 0);
    assert_eq!(asked(&account), "start");

    let (code, said) = account.tiny(&["restart"], &[]);
    assert_eq!(code, 0, "{said}");
    let (second, _, supervised) = account.running();
    assert!(supervised && second != first && !exists(first));
    assert_eq!(asked(&account), "stop start");

    assert_eq!(account.tiny(&["stop"], &[]).0, 0);
    assert_eq!((account.status().0, exists(second)), (3, false));
    assert_eq!(asked(&account), "stop");

    // One that systemd is about to start again
    assert_eq!(account.tiny(&["stop"], &[]).0, 0);
    assert_eq!(asked(&account), "stop");

    // One from a terminal is not systemd's, but the next one is.
    let mut own = account.run(&[]);
    let wait = std::thread::spawn(move || own.wait().unwrap());
    assert_eq!(account.tiny(&["restart"], &[]).0, 0);
    assert_eq!(wait.join().unwrap().code(), Some(0));
    assert!(account.running().2);
    assert_eq!(asked(&account), "start");
}

#[test]
fn a_unit_is_only_for_the_usual_state_folder() {
    let account = Account::new();
    account.write("unit", "");
    assert_eq!(account.tiny(&["start"], &[]).0, 0);
    let (pid, ..) = account.running();
    let folder = account.path("other").display().to_string();
    let other = [("RBEE_STATE_DIR", folder.as_str())];

    account.write("asked", "");
    let (code, said) = account.tiny(&["stop"], &other);
    assert_eq!((code, said.trim()), (0, "tiny_daemon does not run"));
    for command in ["start", "restart"] {
        let (code, said) = account.tiny(&[command], &other);
        assert!(code == 1 && said.contains("without the RBEE_STATE_DIR"), "{said}");
    }

    // One there is stopped, also when it is not ready yet.
    for env in [&other[..], &[other[0], ("TINY", "pauses")]] {
        let mut own = account.command(&["run"], env).stderr(Stdio::null()).spawn().unwrap();
        let state = if env.len() == 1 { "running" } else { "starting" };
        let late = Instant::now() + Duration::from_secs(10);
        loop {
            let output = account.command(&["status"], &other).output().unwrap().stdout;
            if String::from_utf8(output).unwrap().contains(state) {
                break;
            }
            assert!(Instant::now() < late, "it is not {state}");
        }
        let wait = std::thread::spawn(move || own.wait().unwrap());
        let (code, said) = account.tiny(&["stop"], &other);
        assert_eq!((code, said.trim()), (0, "tiny_daemon stopped"));
        wait.join().unwrap();
    }
    assert!(account.read("asked").lines().all(|asked| asked == "cat"), "{}", account.read("asked"));
    assert_eq!(account.running().0, pid);

    // The usual folder by its name
    let usual = account.path(".local/state/rbee").display().to_string();
    assert_eq!(account.tiny(&["stop"], &[("RBEE_STATE_DIR", &usual)]).0, 0);
    assert_eq!((account.status().0, exists(pid)), (3, false));
}

#[test]
fn a_unit_that_can_not_start_is_told_and_nothing_starts_beside_it() {
    let account = Account::new();
    account.write("unit", "fails");
    let (code, said) = account.tiny(&["start"], &[]);
    assert!(code == 1 && said.contains("journalctl --user") && said.ends_with("line 30\n"), "{said}");
    // Else systemd would start it again later.
    assert_eq!(account.read("asked").lines().last(), Some("stop"));

    // systemd would not hand these on
    account.write("unit", "");
    let settings = [("TINY_PORT", "0"), ("TINY_EXTRA", "a"), ("RBEE_BIND_ADDR", " ")];
    let (code, said) = account.tiny(&["start"], &settings);
    assert!(code == 1 && said.contains("Put TINY_PORT, TINY_EXTRA in") && said.contains("tiny.env"), "{said}");
    assert!(!said.contains("RBEE_BIND_ADDR"), "{said}");
    let (code, said) = account.tiny(&["start"], &[("RBEE_STATE_DIR", account.path("other").to_str().unwrap())]);
    assert!(code == 1 && said.contains("without the RBEE_STATE_DIR") && !said.contains("Put"), "{said}");
    account.write(".config/rbee/tiny.env", "TINY_PORT=0\nTINY_EXTRA='a'\n");
    // Shells have their own of this one, such as LD_LIBRARY_PATH in the .bashrc of who uses CUDA.
    let settings = [&settings[..], &[("RUST_LOG", "debug")]].concat();
    assert_eq!(account.tiny(&["start"], &settings).0, 0);
    assert_eq!(account.tiny(&["stop"], &[]).0, 0);

    std::fs::create_dir_all(account.path(".config/systemd/user")).unwrap();
    account.write(".config/systemd/user/rbee-tiny.service", "");
    account.write("no-session", "");
    let (code, said) = account.tiny(&["start"], &[]);
    assert!(code == 1 && said.contains("Failed to connect to bus"), "{said}");
    assert_eq!(account.status().0, 3);

    // Without a unit it does not matter that systemd can not be asked.
    std::fs::remove_file(account.path(".config/systemd/user/rbee-tiny.service")).unwrap();
    assert_eq!(account.tiny(&["start"], &[]).0, 0);
    assert!(!account.running().2);
}

#[test]
fn systemd_is_not_needed() {
    let account = Account::new();
    std::fs::remove_file(account.path("bin/systemctl")).unwrap();
    let path = account.path("bin").display().to_string();
    assert_eq!(account.tiny(&["start"], &[("PATH", &path)]).0, 0);
    assert_eq!(account.tiny(&["restart"], &[("PATH", &path)]).0, 0);
    assert_eq!(account.tiny(&["stop"], &[("PATH", &path)]).0, 0);
}
