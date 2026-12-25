//! The hive as a process: its settings, its record and its end

use nix::sys::signal::{kill, Signal};
use nix::unistd::Pid;
use rbee_contract::{
    ErrorCode, InferReport, JobEvent, WorkerInfo, WorkerList, WorkerSpawned, WorkerState, RELEASED_BUILDS,
};
use rbee_daemon::{local, read, State, HIVE};
use rbee_jobs::JobClient;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::{Child, Command};
use tokio::time::{sleep, timeout};

/// deploy/systemd/rbee-hive.service has it too
const ALREADY_RUNS: i32 = 4;

/// The hive with a home folder of its own, and only these settings in its environment
fn hive(home: &Path, env: &[(&str, &str)]) -> Command {
    // A folder of its own too, because the hive takes the workers that are beside it
    let programs = home.join("programs");
    let program = programs.join("rbee-hive");
    std::fs::create_dir_all(&programs).unwrap();
    // Linked, not copied: another test that forks now would keep a new program open for writing.
    let _ = std::fs::hard_link(env!("CARGO_BIN_EXE_rbee-hive"), &program);
    let mut command = Command::new(program);
    command.args(["--port", "0"]).env_clear().env("HOME", home).envs(env.iter().copied());
    command.stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    command
}

/// Ask it to stop. It was not waited for, so the number is still its own.
fn stop(process: &Child) {
    kill(Pid::from_raw(process.id().unwrap() as i32), Signal::SIGTERM).unwrap();
}

/// What a hive that does not start says, and its exit code
async fn refusal(command: &mut Command, code: i32) -> String {
    let output = timeout(Duration::from_secs(10), command.output()).await.expect("it started").unwrap();
    assert_eq!(output.status.code(), Some(code));
    String::from_utf8(output.stderr).unwrap()
}

/// Talks to the hive of this home folder, once it listens.
async fn client(home: &Path, process: &mut Child) -> JobClient {
    let state_dir = home.join(".local/state/rbee");
    let address = loop {
        match local(&state_dir, &HIVE) {
            Ok(address) => break address,
            Err(_) => assert_eq!(process.try_wait().unwrap(), None),
        }
        sleep(Duration::from_millis(20)).await;
    };
    JobClient {
        http: JobClient::http(),
        base_url: address.url,
        token: address.token,
        name: "hive".into(),
        update: "update".into(),
        version: "test",
    }
}

#[tokio::test]
async fn it_does_not_start_with_a_wrong_or_unsafe_setting() {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_rbee-hive"));
    command.env_clear().env("HOME", home.path()).env("HIVE_PORT", "78x3");
    assert!(refusal(&mut command, 1).await.contains("HIVE_PORT=78x3 is not valid"));

    command = hive(home.path(), &[("RBEE_BIND_ADDR", "0.0.0.0")]);
    assert!(refusal(&mut command, 1).await.contains("set RBEE_TOKEN too"));

    // Its next write would lose what is in there.
    for file in [".local/state/rbee/running-workers.json", ".config/rbee/hive-tokens.json"] {
        let path = home.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{").unwrap();
        let said = refusal(&mut hive(home.path(), &[]), 1).await;
        assert!(said.contains(&format!("{file}. Repair or delete it")), "{said}");
        std::fs::remove_file(path).unwrap();
    }
}

#[tokio::test]
async fn it_runs_and_stops_when_its_log_can_not_be_written() {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let state_dir = home.path().join(".local/state/rbee");
    let unread = |command: &mut Command| {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        command.stderr(writer).spawn().unwrap()
    };
    let mut process = unread(&mut hive(home.path(), &[]));
    while local(&state_dir, &HIVE).is_err() {
        assert_eq!(process.try_wait().unwrap(), None);
        sleep(Duration::from_millis(20)).await;
    }
    let second = unread(&mut hive(home.path(), &[])).wait().await.unwrap();
    assert_eq!(second.code(), Some(ALREADY_RUNS));

    stop(&process);
    let status = timeout(Duration::from_secs(10), process.wait()).await.expect("it still runs").unwrap();
    assert_eq!(status.code(), Some(0));
}

#[tokio::test]
async fn a_stop_ends_its_jobs_and_its_record() {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let config = home.path().join(".config/rbee");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("token"), "made-up\n").unwrap();
    let state_dir: PathBuf = home.path().join(".local/state/rbee");

    // A release that takes a question and never answers
    let release = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let release_url = format!("http://{}", release.local_addr().unwrap());
    let env = [("RBEE_RELEASE_URL", release_url.as_str())];
    let mut process = hive(home.path(), &env).spawn().unwrap();
    let client = client(home.path(), &mut process).await;
    assert_eq!(client.token.as_deref(), Some("made-up"));
    assert!(refusal(&mut hive(home.path(), &env), ALREADY_RUNS).await.contains("rbee-hive already runs as process"));

    let state = client.http.get(format!("{}/v1/state/stream", client.base_url)).bearer_auth("made-up");
    let state = state.send().await.unwrap().error_for_status().unwrap();
    let here = (std::env::consts::OS, std::env::consts::ARCH);
    let build = RELEASED_BUILDS.iter().find(|build| (build.os, build.arch) == here).unwrap();
    let mut job = client.start(&json!({"operation": "worker_install", "backend": build.backend})).await.unwrap();
    let _question = timeout(Duration::from_secs(10), release.accept()).await.unwrap().unwrap();

    stop(&process);
    let end = loop {
        match timeout(Duration::from_secs(12), job.next()).await.expect("the stream is still open") {
            Err(error) => break error,
            Ok(Some(JobEvent::Progress { .. })) => {}
            Ok(other) => panic!("{other:?}"),
        }
    };
    let rbee_jobs::ClientError::Failed(error) = end else { panic!("{end:?}") };
    assert_eq!(error.code, ErrorCode::Unavailable);
    // Its reader does not hold up the end
    timeout(Duration::from_secs(4), state.text()).await.unwrap().unwrap();
    let status = timeout(Duration::from_secs(4), process.wait()).await.expect("it still runs").unwrap();
    assert_eq!(status.code(), Some(0));
    assert!(matches!(read(&state_dir, &HIVE).unwrap(), State::Stopped));
}

/// Command lines of the workers of this home folder
async fn workers(home: &Path) -> Vec<String> {
    let path = format!("{}.*--stop-with-parent", home.display());
    let output = Command::new("pgrep").args(["-af", &path]).output().await.unwrap();
    String::from_utf8(output.stdout).unwrap().lines().map(str::to_string).collect()
}

async fn list(client: &JobClient) -> Vec<WorkerInfo> {
    let job = client.start(&json!({"operation": "worker_list"})).await.unwrap();
    job.finish::<WorkerList>(|_| ()).await.unwrap().workers
}

/// Gives the hive of this home folder a worker program, and the model org/a whose file has the text `load`.
fn add_worker(home: &Path, load: &str) {
    let model = home.join(".cache/rbee/models/org-a-a.gguf");
    let programs = home.join("programs");
    std::fs::create_dir_all(&model).unwrap();
    std::fs::create_dir_all(&programs).unwrap();
    let test = std::env::current_exe().unwrap();
    let mut paths = test.ancestors().map(|folder| folder.join("examples/fake_worker"));
    let program = paths.find(|path| path.is_file()).expect("first: cargo build -p llm-worker-rbee --example fake_worker");
    std::os::unix::fs::symlink(program, programs.join("llm-worker-rbee-cpu")).unwrap();
    std::fs::write(model.join("model.gguf"), load).unwrap();
    std::fs::write(model.join("metadata.json"), r#"{"id": "org/a:a.gguf"}"#).unwrap();
}

/// A proxy that lets nothing through, and the first line of each request that it got
async fn proxy() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let mut connection = tokio::io::BufReader::new(listener.accept().await.unwrap().0);
            let mut line = String::new();
            connection.read_line(&mut line).await.unwrap();
            log.lock().unwrap().push(line.trim().to_string());
            let answer = b"HTTP/1.1 502 Bad Gateway\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
            let _ = connection.write_all(answer).await;
        }
    });
    (url, seen)
}

#[tokio::test]
async fn a_proxy_gets_the_downloads_and_not_what_the_hive_says_to_its_worker() {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let (proxy, seen) = proxy().await;
    let env = [
        ("http_proxy", proxy.as_str()),
        ("RBEE_RELEASE_URL", "http://release.invalid/files"),
        ("HF_ENDPOINT", "http://hub.invalid"),
    ];
    let mut process = hive(home.path(), &env).spawn().unwrap();
    let client = client(home.path(), &mut process).await;
    for download in [
        json!({"operation": "worker_install", "backend": "cpu"}),
        json!({"operation": "model_download", "model": "org/b:b.gguf"}),
    ] {
        client.start(&download).await.unwrap().finish::<serde_json::Value>(|_| ()).await.unwrap_err();
    }
    let requests = |host: &str| seen.lock().unwrap().iter().filter(|line| line.contains(host)).count();
    assert!(requests("GET http://release.invalid/files/SHA256SUMS ") > 0, "{seen:?}");
    assert!(requests(" http://hub.invalid/org/b/resolve/main/b.gguf ") > 0, "{seen:?}");
    seen.lock().unwrap().clear();

    add_worker(home.path(), "");
    let spawn = json!({"operation": "worker_spawn", "model": "org/a", "worker": "cpu"});
    let job = client.start(&spawn).await.unwrap();
    let ready = timeout(Duration::from_secs(20), job.finish::<WorkerSpawned>(|_| ())).await;
    let worker = ready.expect("the worker is not ready").unwrap().worker_id;
    let request = json!({"model": "org/a", "prompt": "Hello"});
    let job = client.start(&json!({"operation": "infer", "worker_id": worker, "request": request})).await.unwrap();
    job.finish::<InferReport>(|_| ()).await.unwrap();
    assert_eq!(*seen.lock().unwrap(), Vec::<String>::new());

    stop(&process);
    timeout(Duration::from_secs(25), process.wait()).await.expect("it still runs").unwrap();
}

#[tokio::test]
async fn a_killed_hive_takes_its_worker_along_and_the_next_one_starts_it_again() {
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    // Does not listen to SIGTERM
    add_worker(home.path(), "deaf");

    let config = home.path().join(".config/rbee");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("hive.env"), "RUST_LOG=debug\n").unwrap();

    let open = [("RBEE_BIND_ADDR", "0.0.0.0"), ("RBEE_TOKEN", "made-up")];
    let mut process = hive(home.path(), &open).spawn().unwrap();
    let first = client(home.path(), &mut process).await;
    let spawn = json!({"operation": "worker_spawn", "model": "org/a", "worker": "cpu"});
    let worker = first.start(&spawn).await.unwrap().finish::<WorkerSpawned>(|_| ()).await.unwrap().worker_id;

    // The hive's file is for its workers too.
    let log = home.path().join(format!(".local/state/rbee/workers/{worker}.log"));
    assert!(std::fs::read_to_string(log).unwrap().contains("DEBUG "));

    // The hive is open to the network and its worker is not.
    let command = workers(home.path()).await.pop().unwrap();
    let port = command.split(" --port ").nth(1).unwrap().split(' ').next().unwrap().parse::<u16>().unwrap();
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_ok());
    let hive_port = first.base_url.rsplit(':').next().unwrap().parse::<u16>().unwrap();
    if cfg!(target_os = "linux") {
        assert!(TcpStream::connect(("127.0.0.2", hive_port)).await.is_ok());
        assert!(TcpStream::connect(("127.0.0.2", port)).await.is_err());
    }
    let stranger = first.http.post(format!("http://127.0.0.1:{port}/v1/jobs"));
    let question = json!({"operation": "infer", "model": "org/a", "prompt": "Hello"});
    assert_eq!(stranger.json(&question).bearer_auth("made-up").send().await.unwrap().status(), 401);

    let request = json!({"model": "org/a", "prompt": "for ever"});
    let mut answer = first.start(&json!({"operation": "infer", "worker_id": worker, "request": request})).await.unwrap();
    assert!(matches!(answer.next().await.unwrap(), Some(JobEvent::Token { .. })));
    process.kill().await.unwrap();
    let gone = async {
        while !workers(home.path()).await.is_empty() {
            sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(Duration::from_secs(5), gone).await.expect("the worker outlives its hive");
    assert!(answer.finish::<InferReport>(|_| ()).await.is_err());

    let mut process = hive(home.path(), &open).spawn().unwrap();
    let second = client(home.path(), &mut process).await;
    let restored = async {
        loop {
            match &list(&second).await[..] {
                [worker] if worker.state == WorkerState::Ready => return worker.clone(),
                _ => sleep(Duration::from_millis(50)).await,
            }
        }
    };
    let restored = timeout(Duration::from_secs(20), restored).await.expect("the worker is not started again");
    assert_eq!(restored.model, "org/a:a.gguf");
    assert_ne!(restored.id, worker);
    let file = std::fs::read_to_string(home.path().join(".local/state/rbee/running-workers.json")).unwrap();
    let wanted = json!([{"model": "org/a:a.gguf", "backend": "cpu", "device": 0}]);
    assert_eq!(serde_json::from_str::<serde_json::Value>(&file).unwrap(), wanted);

    // It does not listen to the end of the hive either, and gets 15 s.
    stop(&process);
    let status = timeout(Duration::from_secs(25), process.wait()).await.expect("it still runs").unwrap();
    assert_eq!((status.code(), workers(home.path()).await), (Some(0), vec![]));
}
