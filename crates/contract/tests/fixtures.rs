//! The TypeScript client is tested against the same files.

use rbee_contract::{
    choose_file, Capabilities, ErrorCode, HiveSnapshot, InstalledWorkers, JobAccepted, JobError, JobEvent, ModelInfo, ModelList,
    NoSingleFile, PairRequest, Paired, QueenSnapshot, Refusal, WorkerList, WorkerSpawned,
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
    assert_same::<Capabilities>(fixture("capabilities"));
    assert_same::<HiveSnapshot>(fixture("hive_state"));
    assert_same::<JobAccepted>(fixture("job_accepted"));
    assert_same::<ModelInfo>(fixture("model_download"));
    assert_same::<ModelList>(fixture("model_list"));
    assert_same::<PairRequest>(fixture("pair_request"));
    assert_same::<Paired>(fixture("paired"));
    assert_same::<InstalledWorkers>(fixture("worker_list_installed"));
    assert_same::<QueenSnapshot>(fixture("queen_state"));
    assert_same::<WorkerList>(fixture("worker_list"));
    assert_same::<WorkerSpawned>(fixture("worker_spawn"));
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
    let expected = fixture("job_events");
    assert_eq!(expected.as_object().unwrap().len(), events.len());
    for (name, event) in events {
        assert_eq!(serde_json::to_value(&event).unwrap(), expected[name]);
        assert_eq!(serde_json::from_value::<JobEvent>(expected[name].clone()).unwrap(), event);
    }
}

#[test]
fn refusals_are_what_the_client_expects() {
    for (name, refusal) in fixture("refusals").as_object().unwrap() {
        let body: Refusal = serde_json::from_value(refusal["body"].clone()).unwrap();
        assert_eq!(serde_json::to_value(&body).unwrap(), refusal["body"]);
        assert_eq!((&refusal["body"]["error"], &refusal["status"]), (&json!(name), &json!(body.error.http_status())));
    }
}

#[test]
fn an_accepted_job_says_where_its_stream_is() {
    let expected = fixture("job_accepted");
    let accepted = JobAccepted::new(expected["job_id"].as_str().unwrap().to_string());
    assert_eq!(serde_json::to_value(accepted).unwrap(), expected);
}

#[test]
fn a_repository_means_the_file_that_the_client_offers() {
    for case in fixture("gguf_files").as_array().unwrap() {
        let files: Vec<&str> = case["files"].as_array().unwrap().iter().map(|file| file.as_str().unwrap()).collect();
        let found = match choose_file(files.iter().copied()) {
            Ok(file) => json!({"files": files, "chosen": file}),
            Err(NoSingleFile::Several(several)) => json!({"files": files, "several": several}),
            Err(NoSingleFile::OnlyParts) => json!({"files": files, "none": "only_parts"}),
            Err(NoSingleFile::NoModel) => json!({"files": files, "none": "no_model"}),
        };
        assert_eq!(&found, case);
    }
}
