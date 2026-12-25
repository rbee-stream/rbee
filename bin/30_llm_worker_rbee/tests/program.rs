//! The worker as a program, with the fake engine of examples/fake_worker.rs

use rbee_contract::{InferReport, EXIT_PORT_TAKEN, PROTOCOL};
use rbee_jobs::{JobClient, RemoteJob};
use serde_json::json;
use std::process::{Output, Stdio};
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::time::{sleep, timeout};

/// Cargo builds the examples together with the tests of the package.
fn program() -> Command {
    let test = std::env::current_exe().unwrap();
    let mut paths = test.ancestors().map(|folder| folder.join("examples/fake_worker"));
    let mut program = Command::new(paths.find(|path| path.is_file()).expect("the example fake_worker is built"));
    program.env_clear().stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    program
}

struct Worker {
    process: Child,
    client: JobClient,
    _folder: tempfile::TempDir,
}

/// Starts a worker whose model file has the text `model`.
fn start(model: &str, port: u16, change: impl FnOnce(&mut Command)) -> Worker {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("model.gguf");
    std::fs::write(&file, model).unwrap();
    let mut program = program();
    program.args(["--model-id", "a/b:c.gguf", "--port", &port.to_string(), "--model"]).arg(file);
    change(&mut program);
    let client = JobClient {
        http: JobClient::http(),
        base_url: format!("http://127.0.0.1:{port}"),
        token: None,
        name: "worker".into(),
        update: "update".into(),
        version: "test",
    };
    Worker { process: program.spawn().unwrap(), client, _folder: folder }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

impl Worker {
    async fn until_health(&self, status: u16) {
        let url = format!("{}/health", self.client.base_url);
        let answers = async {
            while !self.client.http.get(&url).send().await.is_ok_and(|answer| answer.status() == status) {
                sleep(Duration::from_millis(20)).await;
            }
        };
        timeout(Duration::from_secs(20), answers).await.expect("the health that was waited for");
    }

    /// Starts an answer and waits for its first token.
    async fn answer(&self, prompt: &str) -> RemoteJob {
        let request = json!({"operation": "infer", "model": "a/b", "prompt": prompt});
        let mut job = self.client.start(&request).await.unwrap();
        job.next().await.unwrap();
        job
    }

    async fn signal(&self, signal: &str) {
        let pid = self.process.id().unwrap().to_string();
        assert!(Command::new("kill").args([signal, &pid]).status().await.unwrap().success());
    }

    async fn end(self) -> Output {
        timeout(Duration::from_secs(20), self.process.wait_with_output()).await.expect("still runs").unwrap()
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

#[tokio::test]
async fn a_broken_model_ends_the_program_with_the_reason() {
    let output = start("broken", free_port(), |_| {}).end().await;
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("Error: The model is broken"), "{}", stderr(&output));
}

#[tokio::test]
async fn a_taken_port_ends_the_program_before_it_loads() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let output = start("endless", taken.local_addr().unwrap().port(), |_| {}).end().await;
    assert_eq!(output.status.code(), Some(EXIT_PORT_TAKEN));
    assert!(stderr(&output).contains("Could not listen on 127.0.0.1:"), "{}", stderr(&output));
}

#[tokio::test]
async fn a_worker_that_loads_stops_at_once() {
    let worker = start("endless", free_port(), |_| {});
    worker.until_health(503).await;
    worker.signal("-TERM").await;
    let output = timeout(Duration::from_secs(2), worker.end()).await.expect("still runs");
    assert_eq!(output.status.code(), Some(0));
}

#[tokio::test]
async fn a_stop_lets_the_running_answer_end() {
    for signal in ["-TERM", "-INT"] {
        let worker = start("", free_port(), |_| {});
        worker.until_health(200).await;
        let job = worker.answer("for a second").await;
        worker.signal(signal).await;
        assert_eq!(job.finish::<InferReport>(|_| {}).await.unwrap().completion_tokens, 10);
        assert_eq!(worker.end().await.status.code(), Some(0));
    }
}

#[tokio::test]
async fn a_worker_ends_with_its_parent_only_when_told_to() {
    for told in [true, false] {
        let mut worker = start("", free_port(), |program| {
            program.stdin(Stdio::piped());
            if told {
                program.arg("--stop-with-parent");
            }
        });
        worker.until_health(200).await;
        let mut job = worker.answer("for ever").await;
        drop(worker.process.stdin.take());
        let ended = timeout(Duration::from_secs(1), worker.process.wait()).await;
        assert_eq!(ended.is_ok(), told);
        if !told {
            job.next().await.unwrap();
        }
    }
}

#[tokio::test]
async fn the_log_goes_to_stderr_and_follows_rust_log() {
    for (filter, debug) in [(None, false), (Some("debug"), true)] {
        let worker = start("", free_port(), |program| {
            program.envs(filter.map(|filter| ("RUST_LOG", filter)));
        });
        worker.until_health(200).await;
        worker.signal("-TERM").await;
        let output = worker.end().await;
        assert!(stderr(&output).contains(" INFO "), "{}", stderr(&output));
        assert_eq!(stderr(&output).contains("DEBUG "), debug, "{}", stderr(&output));
        assert!(output.stdout.is_empty());
    }
}

/// The hive points it at a file, whose disk can be full.
#[tokio::test]
async fn a_log_that_can_not_be_written_changes_nothing_else() {
    let unread = |program: &mut Command| {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        program.stderr(writer);
    };
    assert_eq!(start("broken", free_port(), unread).end().await.status.code(), Some(1));

    let worker = start("", free_port(), unread);
    worker.until_health(200).await;
    for _ in 0..2 {
        worker.answer("Hello").await.finish::<InferReport>(|_| {}).await.unwrap();
    }
    worker.signal("-TERM").await;
    assert_eq!(worker.end().await.status.code(), Some(0));
}

#[tokio::test]
async fn the_version_has_the_number_of_the_protocol() {
    let output = program().arg("--version").output().await.unwrap();
    let version = String::from_utf8(output.stdout).unwrap();
    assert!(version.contains(env!("CARGO_PKG_VERSION")), "{version}");
    assert!(version.contains(&format!("protocol {PROTOCOL}")), "{version}");
}
