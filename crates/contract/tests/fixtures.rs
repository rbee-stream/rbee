//! The TypeScript client is tested against the same files.

use rbee_contract::{
    Capabilities, ErrorCode, HiveEvent, InstalledWorkers, JobAccepted, JobError, JobEvent, ModelInfo, ModelList,
    WorkerProcesses, WorkerSpawned,
};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};

fn fixture(name: &str) -> Value {
    let path = format!("{}/../../frontend/packages/client/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn assert_same<T: DeserializeOwned + Serialize>(json: Value) {
    let value: T = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(serde_json::to_value(value).unwrap(), json);
}

#[test]
fn results_are_what_the_client_expects() {
    assert_same::<Capabilities>(fixture("v0.2/capabilities"));
    assert_same::<JobAccepted>(fixture("v0.2/job_accepted"));
    assert_same::<ModelInfo>(fixture("v0.2/model_download"));
    assert_same::<ModelList>(fixture("v0.2/model_list"));
    assert_same::<InstalledWorkers>(fixture("v0.2/worker_list_installed"));
    assert_same::<WorkerProcesses>(fixture("v0.2/worker_process_list"));
    assert_same::<WorkerSpawned>(fixture("v0.2/worker_spawn"));
}

#[test]
fn job_events_are_what_the_client_expects() {
    let message = "Model 'nobody/missing' is not on this machine.";
    let events = [
        ("progress", JobEvent::Progress { message: "Checking the model".into(), percent: None }),
        ("progress_percent", JobEvent::Progress { message: "Downloading".into(), percent: Some(42.5) }),
        ("token", JobEvent::Token { text: "Hello".into() }),
        ("result", JobEvent::Result { value: json!({"worker_id": "cuda0-7f3a"}) }),
        ("done", JobEvent::Done),
        ("failed", JobEvent::Failed(JobError::new(ErrorCode::NotFound, message))),
        ("cancelled", JobEvent::Cancelled),
    ];
    let expected = fixture("v0.2/job_events");
    assert_eq!(expected.as_object().unwrap().len(), events.len());
    for (name, event) in events {
        assert_eq!(serde_json::to_value(&event).unwrap(), expected[name]);
        assert_eq!(serde_json::from_value::<JobEvent>(expected[name].clone()).unwrap(), event);
    }
}

#[test]
fn an_accepted_job_says_where_its_stream_is() {
    let expected = fixture("v0.2/job_accepted");
    let accepted = JobAccepted::new(expected["job_id"].as_str().unwrap().to_string());
    assert_eq!(serde_json::to_value(accepted).unwrap(), expected);
}

/// The JSON in the first event of a recorded stream that starts with `start`.
fn recorded(name: &str, start: &str) -> Value {
    let recording = fixture(name);
    let lines = recording["stream"].as_array().unwrap().iter().map(|line| line.as_str().unwrap());
    let json = lines.filter_map(|line| line.strip_prefix("data: ")).find(|data| data.starts_with(start));
    serde_json::from_str(json.unwrap()).unwrap()
}

#[test]
fn results_that_did_not_change_since_0_1_1() {
    assert_same::<HiveEvent>(recorded("v0.1.1/heartbeats", "{\"type\":"));
    assert_same::<InstalledWorkers>(recorded("v0.1.1/worker_list_installed", "{\"workers\":"));
}

#[test]
fn a_worker_in_telemetry_keeps_its_fields() {
    let mut event = recorded("v0.1.1/heartbeats", "{\"type\":");
    event["workers"] = json!([{
        "pid": 1234, "group": "llm", "instance": "8080", "cpu_pct": 1.5, "rss_mb": 512, "io_r_mb_s": 0.0,
        "io_w_mb_s": 0.0, "uptime_s": 60, "gpu_util_pct": 0.0, "vram_mb": 0, "total_vram_mb": 24576,
        "model": "Qwen/Qwen2.5-0.5B-Instruct-GGUF"
    }]);
    assert_same::<HiveEvent>(event);
}
