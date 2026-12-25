//! The commands for hives, with a fake hive program here and on a "remote" machine that a fake ssh reaches

use std::fs::Permissions;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Runs the command in the home folder of the other machine, as sshd does with the login shell. Each argument is
/// logged. "box" is the only machine there is.
const SSH: &str = r#"#!/bin/sh
printf '%s\n' "$@" >> "$TEST/ssh.log"
if [ "$1" = "-G" ]; then echo "user me"; echo "hostname 127.0.0.2"; exit 0; fi
while [ "$1" != "--" ]; do shift; done
[ "$2" = "box" ] || { echo "ssh: Could not resolve hostname $2" >&2; exit 255; }
exec env -i HOME="$TEST/box" TEST="$TEST" PATH="$TEST/bin:/usr/bin:/bin" RBEE_RELEASE_URL="$RBEE_RELEASE_URL" sh -c "$3"
"#;

/// A hive in shell, which "runs" while the file `runs` is there. Its web server is the one of the test.
const HIVE: &str = r#"#!/bin/sh
state="$HOME/.local/state/rbee"
mkdir -p "$state" "$HOME/.config/rbee"
echo "$*" >> "$HOME/hive.log"
case "$1" in
  --version) echo "rbee-hive $(cat "$HOME/version" 2>/dev/null || echo 1.2.3)" ;;
  share)
    [ -e "$HOME/bind" ] || [ "$2" = --show ] || echo 0.0.0.0 > "$HOME/bind"
    echo "{\"port\":$(cat "$TEST/port"),\"bind\":\"$(cat "$HOME/bind")\",\"token\":\"$(cat "$TEST/token")\"}" ;;
  start)
    [ -e "$HOME/other" ] && { echo "Error: rbee-hive already runs with other settings" >&2; exit 4; }
    [ -e "$HOME/broken" ] && { echo "Error: rbee-hive ended at its start" >&2; exit 1; }
    touch "$HOME/runs" ;;
  stop) rm -f "$HOME/runs" ;;
  restart) touch "$HOME/runs" ;;
  status)
    [ -e "$HOME/runs" ] || { echo '{"state":"stopped"}'; exit 3; }
    echo "{\"state\":\"running\",\"pid\":7,\"url\":\"http://127.0.0.1:1\",\"port\":$(cat "$TEST/port"),\"bind\":\"0.0.0.0\",
      \"version\":\"1.2.3\",\"supervised\":false,\"log\":\"$state/hive.log\"}" ;;
  *) exit 9 ;;
esac
"#;

struct Test {
    folder: tempfile::TempDir,
    port: u16,
}

struct Said {
    code: i32,
    out: String,
    err: String,
}

impl Test {
    /// Here is a keeper, on "box" a hive. The hive of the test answers on all addresses of this machine.
    fn new() -> Self {
        // The keeper is linked, not copied: another test that forks now would keep a new program open for writing.
        let folder = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let test = Self { folder, port: hive("made-up") };
        for path in ["bin", "home", "box/.local/bin"] {
            std::fs::create_dir_all(test.path(path)).unwrap();
        }
        std::fs::hard_link(env!("CARGO_BIN_EXE_rbee"), test.path("bin/rbee")).unwrap();
        test.write("port", &test.port.to_string());
        test.write("token", "made-up");
        test.program("bin/ssh", SSH);
        test.program("bin/systemctl", "#!/bin/sh\nexit 1\n");
        test.program("box/.local/bin/rbee-hive", HIVE);
        test
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.path(name), text).unwrap();
    }

    fn program(&self, name: &str, text: &str) {
        self.write(name, text);
        std::fs::set_permissions(self.path(name), Permissions::from_mode(0o755)).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap_or_default()
    }

    /// `rbee` with these arguments
    fn rbee(&self, args: &[&str]) -> Said {
        self.rbee_with(args, &[])
    }

    fn rbee_with(&self, args: &[&str], env: &[(&str, &str)]) -> Said {
        let mut command = Command::new(self.path("bin/rbee"));
        command.args(args).env_clear().env("HOME", self.path("home")).env("TEST", self.folder.path());
        command.env("PATH", format!("{}:/usr/bin:/bin", self.path("bin").display()));
        command.env("RBEE_RELEASE_URL", format!("file://{}", self.path("release").display()));
        command.envs(env.iter().copied());
        let mut child =
            command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(b"made-up\n").unwrap();
        let output = child.wait_with_output().unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        Said { code: output.status.code().unwrap(), out: text(output.stdout), err: text(output.stderr) }
    }

    fn list(&self) -> Vec<serde_json::Value> {
        serde_json::from_str(&self.rbee(&["hive", "list", "--json"]).out).unwrap()
    }

    /// What the list has for "box"
    fn listed(&self) -> serde_json::Value {
        self.list().into_iter().find(|machine| machine["name"] == "box").unwrap_or_default()
    }

    /// The names on the list
    fn names(&self) -> Vec<String> {
        self.list().iter().map(|machine| machine["name"].as_str().unwrap().to_string()).collect()
    }
}

/// The web server of a hive, which gives its code only for the token
fn hive(token: &'static str) -> u16 {
    let listener = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async move {
            use axum::http::{HeaderMap, StatusCode};
            let code = move |headers: HeaderMap| async move {
                match headers.get("authorization").map(|value| value == format!("Bearer {token}").as_str()) {
                    Some(true) => Ok(axum::Json(serde_json::json!({"code": "ABCD-EFGH", "paired_tokens": 0}))),
                    _ => Err((StatusCode::UNAUTHORIZED, r#"{"error":"no token"}"#)),
                }
            };
            let app = axum::Router::new()
                .route("/v1/pair/code", axum::routing::get(code))
                .layer(rbee_jobs::protocol_layer());
            axum::serve(tokio::net::TcpListener::from_std(listener).unwrap(), app).await.unwrap();
        });
    });
    port
}

#[test]
fn a_start_on_another_machine_puts_it_on_the_list_and_tells_its_code() {
    let test = Test::new();
    let said = test.rbee(&["hive", "start", "box"]);
    assert_eq!(said.code, 0, "{}", said.err);
    let url = format!("http://127.0.0.2:{}", test.port);
    for part in [url.as_str(), "ABCD-EFGH", "hive.log"] {
        assert_eq!((said.out.matches(part).count(), said.err.contains(part)), (1, false), "{part} in {}", said.out);
    }
    let json: serde_json::Value = serde_json::from_str(&test.rbee(&["hive", "start", "box", "--json"]).out).unwrap();
    assert_eq!((&json["url"], &json["code"]), (&url.clone().into(), &"ABCD-EFGH".into()));
    let listed = test.listed();
    assert_eq!((&listed["url"], &listed["ssh"], &listed["has_token"]), (&url.into(), &"box".into(), &true.into()));

    // Only the list and the header have the token.
    assert!(!test.read("ssh.log").contains("made-up") && !(said.err + &said.out).contains("made-up"));
    let machines = test.path("home/.config/rbee/machines.json");
    assert_eq!(std::fs::metadata(machines).unwrap().permissions().mode() & 0o777, 0o600);
    let options = "-o\nBatchMode=yes\n-o\nConnectTimeout=10\n-o\nServerAliveInterval=10\n-o\nServerAliveCountMax=3\n--\nbox\n";
    assert!(test.read("ssh.log").starts_with(options), "{}", test.read("ssh.log"));

    let said = test.rbee(&["hive", "pair-code", "box"]);
    assert_eq!((said.code, said.out.as_str()), (0, "ABCD-EFGH\n"));
}

#[test]
fn a_hive_that_can_not_be_reached_from_here_is_no_success() {
    let test = Test::new();
    // Nothing listens there.
    let closed = std::net::TcpListener::bind("127.0.0.2:0").unwrap().local_addr().unwrap().port();
    test.write("port", &closed.to_string());
    let said = test.rbee(&["hive", "start", "box"]);
    assert_eq!(said.code, 1);
    assert!(said.err.contains(&format!("Open TCP port {closed}")), "{}", said.err);

    // Its own user closed it on purpose.
    let test = Test::new();
    test.write("box/bind", "127.0.0.1");
    let said = test.rbee(&["hive", "start", "box"]);
    assert!(said.code == 1 && said.err.contains("rbee-hive share --bind 0.0.0.0"), "{}", said.err);
    assert!(test.listed().is_null());
}

#[test]
fn an_address_that_the_user_chose_stays_while_it_works() {
    let test = Test::new();
    let chosen = format!("http://127.0.0.3:{}", test.port);
    test.rbee(&["hive", "add", "box", &chosen]);
    assert_eq!(test.rbee(&["hive", "start", "box"]).code, 0);
    assert_eq!(test.listed()["url"], chosen);

    test.rbee(&["hive", "add", "box", "http://127.0.0.3:1"]);
    assert_eq!(test.rbee(&["hive", "start", "box"]).code, 0);
    assert_eq!(test.listed()["url"], format!("http://127.0.0.2:{}", test.port));
}

#[test]
fn a_machine_is_the_same_by_its_own_name_and_by_the_one_for_ssh() {
    let test = Test::new();
    release(&test);
    let url = format!("http://127.0.0.2:{}", test.port);
    test.rbee(&["hive", "add", "gpu", &url, "--ssh", "box"]);
    let commands: [&[&str]; 7] =
        [&["start"], &["status"], &["pair-code"], &["restart"], &["install"], &["install", "--start"], &["stop"]];
    for command in commands {
        let said = test.rbee(&[&["hive"], command, &["box"]].concat());
        assert_eq!(said.code, 0, "{command:?}: {}", said.err);
        assert_eq!(test.names(), ["gpu", "localhost"], "{command:?}");
    }
    assert_eq!(test.rbee(&["hive", "uninstall", "box"]).code, 0);
    assert_eq!(test.names(), ["localhost"]);

    for name in ["gpu", "old"] {
        test.rbee(&["hive", "add", name, &url, "--ssh", "box"]);
    }
    for command in [&["hive", "start", "box"][..], &["hive", "remove", "box"], &["model", "--hive", "box", "list"]] {
        let said = test.rbee(command);
        assert!(said.code == 1 && said.err.contains("Use one of: gpu, old"), "{}", said.err);
    }
    // One that the list calls so goes first.
    test.rbee(&["hive", "add", "box", &url]);
    assert_eq!(test.rbee(&["hive", "remove", "box"]).err, "Removed 'box'\n");
    test.rbee(&["hive", "remove", "old"]);
    assert_eq!(test.rbee(&["hive", "remove", "box"]).err, "Removed 'gpu'\n");
}

#[test]
fn a_log_that_no_terminal_shows_has_no_colours() {
    let said = Test::new().rbee_with(&["hive", "start", "box"], &[("RUST_LOG", "trace")]);
    assert!(said.err.contains("DEBUG") && !said.err.contains('\x1b'), "{}", said.err);
}

#[test]
fn a_log_on_a_terminal_has_colours_unless_no_color_is_set() {
    use std::io::Read;
    let test = Test::new();
    test.rbee(&["hive", "add", "box", &format!("http://127.0.0.2:{}", test.port)]);
    for (no_color, colours) in [("", true), ("1", false)] {
        let nix::pty::OpenptyResult { master, slave } = nix::pty::openpty(None, None).unwrap();
        let mut command = Command::new(test.path("bin/rbee"));
        command.args(["hive", "pair-code", "box"]).env_clear().env("HOME", test.path("home"));
        command.env("RUST_LOG", "trace").env("NO_COLOR", no_color).stdout(Stdio::null()).stderr(slave);
        let mut child = command.spawn().unwrap();
        // Closes this side of the terminal, so that the reading ends with the program.
        drop(command);
        let mut said = Vec::new();
        let _ = std::fs::File::from(master).read_to_end(&mut said);
        child.wait().unwrap();
        let said = String::from_utf8(said).unwrap();
        assert!(said.contains("DEBUG"), "{said}");
        assert_eq!(said.contains('\x1b'), colours, "{said}");
    }
}

#[test]
fn a_restart_gives_the_list_the_new_port_and_token() {
    for command in ["restart", "install"] {
        let test = Test::new();
        release(&test);
        assert_eq!(test.rbee(&["hive", "start", "box"]).code, 0);
        // Another hive answers on the port that this one had.
        let port = hive("made-up-2");
        test.write("port", &port.to_string());
        test.write("token", "made-up-2");
        let said = test.rbee(&["hive", command, "box"]);
        assert_eq!(said.code, 0, "{}", said.err);
        assert_eq!(test.listed()["url"], format!("http://127.0.0.2:{port}"));
        assert_eq!(test.rbee(&["hive", "pair-code", "box"]).code, 0);
    }
}

#[test]
fn a_restart_opens_nothing_and_a_failed_one_changes_no_list() {
    let test = Test::new();
    let chosen = format!("http://127.0.0.3:{}", test.port);
    test.rbee(&["hive", "add", "box", &chosen]);
    test.write("box/bind", "127.0.0.1");
    assert_eq!(test.rbee(&["hive", "restart", "box"]).code, 0);
    assert_eq!((test.read("box/bind").as_str(), &test.listed()["url"]), ("127.0.0.1", &chosen.into()));
    assert!(!test.read("box/hive.log").contains("share\n"));

    let list = test.read("home/.config/rbee/machines.json");
    test.write("token", "made-up-2");
    test.write("box/other", "");
    assert_eq!(test.rbee(&["hive", "start", "box"]).code, 1);
    assert_eq!(test.read("home/.config/rbee/machines.json"), list);

    // The port in the advice is that of the hive, whatever the address in the list.
    test.rbee(&["hive", "add", "box", "http://127.0.0.3:1"]);
    test.write("port", "4242");
    let said = test.rbee(&["hive", "restart", "box"]);
    assert!(said.code == 1 && said.err.contains("Open TCP port 4242 there"), "{}", said.err);
}

#[test]
fn a_command_fails_with_the_words_of_the_hive_or_of_ssh() {
    let test = Test::new();
    test.write("box/other", "");
    let said = test.rbee(&["hive", "start", "box"]);
    assert!(said.code == 1 && said.err.contains("other settings"), "{}", said.err);
    assert!(said.err.contains("rbee hive restart box"), "{}", said.err);
    std::fs::remove_file(test.path("box/other")).unwrap();
    test.write("box/broken", "");
    assert!(test.rbee(&["hive", "start", "box"]).err.contains("ended at its start"));

    for command in ["start", "stop", "status", "restart", "install"] {
        let said = test.rbee(&["hive", command, "nowhere"]);
        assert_eq!(said.code, 1);
        assert!(said.err.contains("Cannot connect to 'nowhere'"), "{}", said.err);
        assert!(said.err.contains("Could not resolve hostname") && !said.err.contains("Install it"), "{}", said.err);
    }
    assert!(test.rbee(&["hive", "status", "--", "-oProxyCommand=id"]).err.contains("not a name for ssh"));

    std::fs::remove_file(test.path("box/.local/bin/rbee-hive")).unwrap();
    let said = test.rbee(&["hive", "status", "box"]);
    assert!(said.code == 1 && said.err.contains("rbee hive install box"), "{}", said.err);
    assert!(test.rbee(&["hive", "status"]).err.contains("https://rbee.stream/install"));
}

#[test]
fn status_has_the_exit_code_of_the_hive() {
    let test = Test::new();
    let said = test.rbee(&["hive", "status", "box"]);
    assert_eq!((said.code, said.out.contains("stopped")), (3, true));
    test.rbee(&["hive", "start", "box"]);
    let said = test.rbee(&["hive", "status", "box"]);
    assert_eq!((said.code, said.out.contains("running")), (0, true));
    test.rbee(&["hive", "stop", "box"]);
    assert_eq!(test.rbee(&["hive", "status", "box"]).code, 3);
}

#[test]
fn the_same_commands_work_on_this_machine_without_ssh() {
    let test = Test::new();
    std::fs::create_dir_all(test.path("home/.local/bin")).unwrap();
    test.program("home/.local/bin/rbee-hive", HIVE);
    assert_eq!(test.rbee(&["hive", "status"]).code, 3);
    test.write("home/runs", "");
    assert_eq!(test.rbee(&["hive", "status", "localhost"]).code, 0);
    assert_eq!(test.rbee(&["hive", "stop"]).code, 0);
    assert_eq!(test.rbee(&["hive", "status"]).code, 3);
    // The one beside the keeper goes first.
    test.program("bin/rbee-hive", "#!/bin/sh\necho 'Error: the other one' >&2; exit 1\n");
    assert!(test.rbee(&["hive", "stop"]).err.contains("the other one"));
    assert_eq!(test.read("ssh.log"), "");
}

#[test]
fn the_hive_of_this_machine_is_asked_and_stopped_also_with_a_broken_list() {
    let test = Test::new();
    test.program("bin/rbee-hive", HIVE);
    std::fs::create_dir_all(test.path("home/.config/rbee")).unwrap();
    test.write("home/.config/rbee/machines.json", "[{bad");
    test.write("home/runs", "");
    assert_eq!(test.rbee(&["hive", "list"]).code, 1);
    assert_eq!(test.rbee(&["hive", "status"]).code, 0);
    assert_eq!(test.rbee(&["hive", "stop"]).code, 0);
    assert_eq!(test.rbee(&["hive", "status"]).code, 3);
}

#[test]
fn a_code_that_can_not_be_had_is_an_error_of_its_own() {
    let test = Test::new();
    let said = test.rbee(&["hive", "pair-code", "gpu"]);
    assert!(said.code == 1 && said.err.contains("Unknown machine 'gpu'"), "{}", said.err);
    let said = test.rbee(&["hive", "pair-code"]);
    assert!(said.code == 1 && said.err.contains("does not run"), "{}", said.err);
    test.rbee(&["hive", "add", "gone", "http://127.0.0.1:1"]);
    let said = test.rbee(&["hive", "pair-code", "gone"]);
    assert!(said.code == 1 && said.err.contains("Could not reach hive 'gone'"), "{}", said.err);
    assert_eq!(said.out, "");
}

#[test]
fn without_a_queen_the_command_that_starts_it_is_named_and_nothing_starts() {
    let test = Test::new();
    test.program("bin/queen-rbee", "#!/bin/sh\necho \"$*\" >> \"$HOME/queen.log\"\n");
    for command in [&["status"][..], &["infer", "--model", "m", "Hello"]] {
        let said = test.rbee(command);
        assert!(said.code == 1 && said.err.contains("rbee queen start"), "{}", said.err);
        assert_eq!(said.out, "");
    }
    assert_eq!(test.read("home/queen.log"), "");
}

#[test]
fn a_queen_that_does_not_start_is_an_error_with_its_reason() {
    let test = Test::new();
    test.program("bin/queen-rbee", "#!/bin/sh\necho 'Error: the port is taken' >&2; exit 1\n");
    let said = test.rbee(&["queen", "start"]);
    assert!(said.code == 1 && said.err.contains("the port is taken"), "{}", said.err);
    assert_eq!(said.out, "");
}

/// A release for this platform, whose programs are scripts
fn release(test: &Test) {
    std::fs::create_dir_all(test.path("release")).unwrap();
    test.program("release/rbee-hive", &HIVE.replace("|| echo 1.2.3", "|| echo 9.9.9"));
    test.program("release/rbee", "#!/bin/sh\necho rbee 9.9.9\n");
    test.program("release/queen-rbee", "#!/bin/sh\n");
    let script = r#"cd "$0"
        case "$(uname -s)" in Linux) os=linux ;; *) os=macos ;; esac
        case "$(uname -m)" in x86_64|amd64) cpu=x86_64 ;; *) cpu=aarch64 ;; esac
        name="rbee-$os-$cpu.tar.gz"
        tar -czf "$name" rbee rbee-hive queen-rbee
        { sha256sum "$name" 2>/dev/null || shasum -a 256 "$name"; } > SHA256SUMS"#;
    assert!(Command::new("sh").args(["-c", script]).arg(test.path("release")).status().unwrap().success());
}

#[test]
fn an_install_starts_a_hive_that_ran_again_and_keeps_its_settings() {
    let test = Test::new();
    release(&test);
    let said = test.rbee(&["hive", "install", "box"]);
    assert!(said.code == 0 && said.out.contains("9.9.9"), "{}", said.err);
    assert!(!test.read("box/hive.log").contains("restart"));

    assert_eq!(test.rbee(&["hive", "start", "box"]).code, 0);
    test.write("box/bind", "10.0.0.5");
    let said = test.rbee(&["hive", "install", "box"]);
    assert_eq!(said.code, 0, "{}", said.err);
    assert!(test.read("box/hive.log").ends_with("--version\nstatus\nshare --show\nrestart\nstatus\n"), "{}", test.read("box/hive.log"));
    assert_eq!(test.read("box/bind"), "10.0.0.5");

    // A file of the user, which is not taken when it does not run there
    test.program("mine", &HIVE.replace("|| echo 1.2.3", "|| echo 7.7.7"));
    let mine = test.path("mine").display().to_string();
    let said = test.rbee(&["hive", "install", "box", "--binary", &mine]);
    assert!(said.code == 0 && said.out.contains("7.7.7"), "{}", said.err);
    test.write("mine", "no program");
    let said = test.rbee(&["hive", "install", "box", "--binary", &mine]);
    assert!(said.code == 1 && said.err.contains("no rbee-hive that runs"), "{}", said.err);
    assert!(test.read("box/.local/bin/rbee-hive").contains("7.7.7"));
    assert!(!test.path("box/.local/bin/.rbee-hive.new").exists());

    std::fs::remove_dir_all(test.path("release")).unwrap();
    let said = test.rbee(&["hive", "install", "box"]);
    assert!(said.code == 1 && said.err.contains("download failed"), "{}", said.err);
    assert!(test.rbee(&["hive", "install", "localhost"]).err.contains("https://rbee.stream/install"));
}

#[test]
fn an_install_that_starts_the_hive_works_whatever_ran_there() {
    let install = ["hive", "install", "box", "--start"];
    // Nothing, or a hive that only its own machine reaches: `start` refuses that one, because its settings change.
    for runs in [false, true] {
        let test = Test::new();
        release(&test);
        if runs {
            test.write("box/runs", "");
            test.write("box/other", "");
        }
        let said = test.rbee(&install);
        assert!(said.code == 0 && said.out.contains("ABCD-EFGH"), "{}", said.err);
        assert_eq!(test.listed()["url"], format!("http://127.0.0.2:{}", test.port));
        assert!(test.read("box/hive.log").contains("share\n"));

        // One on the list keeps its settings.
        test.write("box/hive.log", "");
        assert_eq!(test.rbee(&install).code, 0);
        assert!(test.read("box/hive.log").contains("share --show\nrestart\n"), "{}", test.read("box/hive.log"));
    }

    // One in RBEE_HIVES can not be put in the file.
    let test = Test::new();
    release(&test);
    std::fs::create_dir_all(test.path("home/.config/rbee")).unwrap();
    let settings = format!("RBEE_HIVES=box=http://127.0.0.3:{}\nRBEE_TOKEN=made-up\n", test.port);
    test.write("home/.config/rbee/queen.env", &settings);
    for command in ["start", "restart"] {
        let said = test.rbee(&install);
        assert!(said.code == 0 && said.out.contains("127.0.0.3"), "{}", said.err);
        assert!(test.read("box/hive.log").ends_with(&format!("{command}\nstatus\n")), "{}", test.read("box/hive.log"));
        assert!(!test.path("home/.config/rbee/machines.json").exists());
    }

    // Nothing is installed under a name that the list can not have.
    let said = test.rbee(&["hive", "install", "a,b", "--start"]);
    assert!(said.code == 1 && said.err.contains("not a name for a machine"), "{}", said.err);
}

#[test]
fn a_hive_from_the_environment_starts_as_the_others_do() {
    let test = Test::new();
    std::fs::create_dir_all(test.path("home/.config/rbee")).unwrap();
    let settings = format!("RBEE_HIVES=box=http://127.0.0.3:{}\nRBEE_TOKEN=made-up\n", test.port);
    test.write("home/.config/rbee/queen.env", &settings);
    for command in ["start", "stop", "start", "restart"] {
        let said = test.rbee(&["hive", command, "box"]);
        assert_eq!(said.code, 0, "{}", said.err);
        assert!(command == "stop" || said.out.contains("http://127.0.0.3:"), "{}", said.out);
    }
    // Its settings and the list are those of the user.
    assert!(!test.read("box/hive.log").contains("share"), "{}", test.read("box/hive.log"));
    assert!(!test.path("home/.config/rbee/machines.json").exists());
}

#[test]
fn an_install_tells_whether_the_hive_runs_now() {
    let test = Test::new();
    release(&test);
    let said = test.rbee(&["hive", "install", "box"]);
    assert!(said.code == 0 && said.err.contains("Start it with: rbee hive start box"), "{}", said.err);
    assert_eq!(test.rbee(&["hive", "start", "box"]).code, 0);
    let said = test.rbee(&["hive", "install", "box", "--json"]);
    assert!(said.code == 0 && said.err.contains("runs again") && !said.err.contains("Start it with"), "{}", said.err);
    let json: serde_json::Value = serde_json::from_str(&said.out).unwrap();
    assert_eq!((&json["version"], &json["runs"]), (&"rbee-hive 9.9.9".into(), &true.into()));
}

#[test]
fn a_log_filter_that_is_not_valid_is_an_error() {
    let rbee = |filter| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rbee"));
        let test = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        command.args(["hive", "list"]).env_clear().env("HOME", test.path()).env("RUST_LOG", filter);
        let output = command.output().unwrap();
        (output.status.code(), String::from_utf8(output.stderr).unwrap())
    };
    let (code, said) = rbee("rbee=loud");
    assert!(code == Some(1) && said.contains("RUST_LOG=rbee=loud is not valid"), "{said}");
    for filter in ["", "rbee=debug"] {
        assert_eq!(rbee(filter), (Some(0), String::new()));
    }
}

/// `rbee hive add` in a terminal of its own, which gets `typed` when the program asks for the token. Its exit code, and
/// whether the terminal showed what is typed while it asked and after that.
fn add_at_a_terminal(test: &Test, typed: &[u8]) -> (Option<i32>, bool, bool) {
    use nix::sys::termios::{tcgetattr, LocalFlags};
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    let nix::pty::OpenptyResult { master, slave } = nix::pty::openpty(None, None).unwrap();
    let mut command = Command::new(test.path("bin/rbee"));
    command.args(["hive", "add", "box", "http://127.0.0.3:1"]).env_clear().env("HOME", test.path("home"));
    command.stdin(slave.try_clone().unwrap()).stdout(Stdio::null()).stderr(Stdio::piped());
    // SAFETY: both are single system calls, which are allowed between fork and exec.
    unsafe {
        command.pre_exec(|| {
            nix::unistd::setsid()?;
            // Ctrl+C there is then for this program.
            nix::errno::Errno::result(nix::libc::ioctl(0, nix::libc::TIOCSCTTY as _, 0))?;
            Ok(())
        });
    }
    let shows = || tcgetattr(&slave).unwrap().local_flags.contains(LocalFlags::ECHO);
    let mut child = command.spawn().unwrap();
    child.stderr.as_mut().unwrap().read_exact(&mut [0; 5]).unwrap();
    let late = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while shows() && std::time::Instant::now() < late {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let asking = shows();
    std::fs::File::from(master.try_clone().unwrap()).write_all(typed).unwrap();
    while child.try_wait().unwrap().is_none() {
        if std::time::Instant::now() > late {
            child.kill().unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    (child.wait().unwrap().code(), asking, shows())
}

#[test]
fn a_token_is_typed_unseen_and_the_terminal_is_as_before_after_it() {
    let test = Test::new();
    assert_eq!(add_at_a_terminal(&test, b"\x03"), (Some(130), false, true));
    assert!(test.listed().is_null());
    assert_eq!(add_at_a_terminal(&test, b"made-up\n"), (Some(0), false, true));
    assert_eq!(test.listed()["has_token"], true);
}

#[test]
fn an_uninstall_removes_only_the_hive_and_names_the_rest() {
    let test = Test::new();
    assert_eq!(test.rbee(&["hive", "start", "box"]).code, 0);
    let data = ["box/.local/share/rbee", "box/.cache/rbee"];
    data.iter().for_each(|folder| std::fs::create_dir_all(test.path(folder)).unwrap());
    let programs = ["box/.local/bin/rbee", "box/.local/bin/queen-rbee"];
    programs.iter().for_each(|program| test.program(program, "#!/bin/sh\n"));
    let said = test.rbee(&["hive", "uninstall", "box"]);
    assert_eq!(said.code, 0, "{}", said.err);
    assert!(!test.path("box/runs").exists() && !test.path("box/.local/bin/rbee-hive").exists());
    for left in ["box/.config/rbee", "box/.local/state/rbee"].into_iter().chain(data).chain(programs) {
        assert!(said.out.lines().any(|line| line == test.path(left).display().to_string()), "{}", said.out);
    }
    assert!(test.listed().is_null());
}

#[test]
fn an_uninstall_does_not_claim_what_it_did_not_do() {
    let test = Test::new();
    assert_eq!(test.rbee(&["hive", "start", "box"]).code, 0);
    // On the PATH there, and beside the keeper here
    let other = test.path("bin/rbee-hive");
    std::fs::rename(test.path("box/.local/bin/rbee-hive"), &other).unwrap();
    test.write("home/runs", "");
    for name in ["box", "localhost"] {
        let said = test.rbee(&["hive", "uninstall", name]);
        assert!(said.code == 1 && said.err.contains(&other.display().to_string()), "{}", said.err);
    }
    assert!(test.path("box/runs").exists() && test.path("home/runs").exists() && !test.listed().is_null());

    // Behind the one that is removed
    test.program("box/.local/bin/rbee-hive", HIVE);
    let said = test.rbee(&["hive", "uninstall", "box"]);
    assert!(said.code == 1 && said.err.contains(&other.display().to_string()), "{}", said.err);
    assert!(!test.path("box/.local/bin/rbee-hive").exists() && !test.listed().is_null());

    std::fs::remove_file(other).unwrap();
    assert_eq!(test.rbee(&["hive", "uninstall", "box"]).code, 0);
    assert!(test.listed().is_null());
}

#[test]
fn a_program_that_does_not_work_can_be_replaced_and_removed() {
    let test = Test::new();
    release(&test);
    test.program("mine", HIVE);
    let mine = test.path("mine").display().to_string();
    let broken = "#!/nowhere/sh\n";
    for install in [&["hive", "install", "box"][..], &["hive", "install", "box", "--binary", &mine]] {
        test.program("box/.local/bin/rbee-hive", broken);
        let said = test.rbee(install);
        assert_eq!(said.code, 0, "{}", said.err);
        assert_eq!(test.rbee(&["hive", "status", "box"]).code, 3);
    }
    std::fs::create_dir_all(test.path("home/.local/bin")).unwrap();
    for (name, folder) in [("box", "box"), ("localhost", "home")] {
        let program = format!("{folder}/.local/bin/rbee-hive");
        test.program(&program, broken);
        let said = test.rbee(&["hive", "uninstall", name]);
        assert!(said.code == 0 && said.err.contains("does not work"), "{}", said.err);
        assert!(!test.path(&program).exists());
    }
    assert!(test.rbee(&["hive", "uninstall", "nowhere"]).err.contains("Cannot connect"));
}
