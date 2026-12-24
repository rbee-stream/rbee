//! The hive as a process: its settings, its record and its end

use rbee_contract::{ErrorCode, JobEvent};
use rbee_daemon::{local, read, State, HIVE};
use rbee_jobs::JobClient;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::process::Command;
use tokio::time::{sleep, timeout};

/// The hive with a home folder of its own, and only these settings in its environment
fn hive(home: &Path, env: &[(&str, &str)]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rbee-hive"));
    command.args(["--port", "0"]).env_clear().env("HOME", home).envs(env.iter().copied());
    command.stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    command
}

/// What a hive that does not start says
async fn refusal(command: &mut Command) -> String {
    let output = timeout(Duration::from_secs(10), command.output()).await.expect("it started").unwrap();
    assert_eq!(output.status.code(), Some(1));
    String::from_utf8(output.stderr).unwrap()
}

#[tokio::test]
async fn it_does_not_start_with_a_wrong_or_unsafe_setting() {
    let home = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_rbee-hive"));
    command.env_clear().env("HOME", home.path()).env("HIVE_PORT", "78x3");
    assert!(refusal(&mut command).await.contains("HIVE_PORT=78x3 is not valid"));

    command = hive(home.path(), &[("RBEE_BIND_ADDR", "0.0.0.0")]);
    assert!(refusal(&mut command).await.contains("set RBEE_TOKEN too"));
    command = hive(home.path(), &[("RBEE_WORKER_BIND_ADDR", "0.0.0.0")]);
    assert!(refusal(&mut command).await.contains("RBEE_WORKER_BIND_ADDR=0.0.0.0"));
}

#[tokio::test]
async fn it_runs_and_stops_when_its_log_can_not_be_written() {
    let home = tempfile::tempdir().unwrap();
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
    assert_eq!(second.code(), Some(1));

    // SAFETY: a signal to a process that this test started and has not waited for.
    unsafe { libc::kill(process.id().unwrap() as i32, libc::SIGTERM) };
    let status = timeout(Duration::from_secs(10), process.wait()).await.expect("it still runs").unwrap();
    assert_eq!(status.code(), Some(0));
}

#[tokio::test]
async fn a_stop_ends_its_jobs_and_its_record() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config/rbee");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("token"), "made-up\n").unwrap();
    let state_dir: PathBuf = home.path().join(".local/state/rbee");

    // A worker catalog that takes a question and never answers
    let catalog = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let catalog_url = format!("http://{}", catalog.local_addr().unwrap());
    let env = [("WORKER_CATALOG_URL", catalog_url.as_str())];
    let mut process = hive(home.path(), &env).spawn().unwrap();
    let address = loop {
        match local(&state_dir, &HIVE) {
            Ok(address) => break address,
            Err(_) => assert_eq!(process.try_wait().unwrap(), None),
        }
        sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(address.token.as_deref(), Some("made-up"));
    assert!(refusal(&mut hive(home.path(), &env)).await.contains("rbee-hive already runs as process"));

    let client = JobClient {
        http: JobClient::http(),
        base_url: address.url,
        token: address.token,
        name: "hive".into(),
        update: "update".into(),
        version: "test",
    };
    let state = client.http.get(format!("{}/v1/heartbeats/stream", client.base_url)).bearer_auth("made-up");
    let state = state.send().await.unwrap().error_for_status().unwrap();
    let mut job = client.start(&json!({"operation": "worker_catalog_list"})).await.unwrap();
    let _question = timeout(Duration::from_secs(10), catalog.accept()).await.unwrap().unwrap();

    // SAFETY: a signal to a process that this test started and has not waited for.
    unsafe { libc::kill(process.id().unwrap() as i32, libc::SIGTERM) };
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
