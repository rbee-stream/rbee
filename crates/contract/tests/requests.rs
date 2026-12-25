//! What the programs send each other parses, and a wrong body says what is wrong with it.

use rbee_contract::{Backend, HiveOperation, Input, QueenRequest, WorkerRequest};
use serde_json::json;

const MODEL: &str = "Qwen/Qwen2.5-0.5B-Instruct-GGUF";

fn error<T: serde::de::DeserializeOwned>(body: serde_json::Value) -> String {
    serde_json::from_value::<T>(body).err().expect("should be refused").to_string()
}

/// The keeper sends the same body to a queen and to a hive.
#[test]
fn a_hive_takes_what_the_queen_takes() {
    let cases = [
        (json!({"operation": "model_list", "hive_id": "localhost"}), HiveOperation::ModelList),
        (
            json!({"operation": "model_download", "hive_id": "localhost", "model": MODEL}),
            HiveOperation::ModelDownload { model: MODEL.into() },
        ),
        (
            json!({"operation": "worker_spawn", "hive_id": "localhost", "model": MODEL, "worker": "cuda", "device": 1}),
            HiveOperation::WorkerSpawn { model: MODEL.into(), worker: Some(Backend::Cuda), device: Some(1) },
        ),
        (
            json!({"operation": "worker_spawn", "hive_id": "localhost", "model": MODEL}),
            HiveOperation::WorkerSpawn { model: MODEL.into(), worker: None, device: None },
        ),
    ];
    for (body, operation) in cases {
        assert_eq!(serde_json::from_value::<HiveOperation>(body.clone()).unwrap(), operation);
        let request = QueenRequest::Hive { hive_id: "localhost".into(), operation };
        assert_eq!(serde_json::from_value::<QueenRequest>(body.clone()).unwrap(), request);
        assert_eq!(serde_json::to_value(request).unwrap(), body);
    }
}

#[test]
fn a_hive_needs_no_hive_id() {
    let operation: HiveOperation = serde_json::from_value(json!({"operation": "model_list"})).unwrap();
    assert_eq!(operation, HiveOperation::ModelList);
}

#[test]
fn a_wrong_request_names_what_is_wrong() {
    let unknown = json!({"operation": "model_dowload", "hive_id": "localhost"});
    assert!(error::<HiveOperation>(unknown.clone()).contains("unknown variant `model_dowload`"));
    assert!(error::<QueenRequest>(unknown.clone()).contains("unknown variant `model_dowload`"));
    assert!(error::<WorkerRequest>(unknown).contains("unknown variant `model_dowload`"));

    let no_model = json!({"operation": "worker_spawn", "hive_id": "localhost"});
    assert!(error::<HiveOperation>(no_model.clone()).contains("missing field `model`"));
    assert!(error::<QueenRequest>(no_model).contains("missing field `model`"));

    assert!(error::<QueenRequest>(json!({"operation": "model_list"})).contains("missing field `hive_id`"));
    assert!(error::<QueenRequest>(json!({"hive_id": "localhost"})).contains("missing field `operation`"));

    assert!(error::<WorkerRequest>(json!({"operation": "infer", "prompt": "Hi"})).contains("missing field `model`"));
    let no_input = json!({"operation": "infer", "model": MODEL});
    assert!(error::<WorkerRequest>(no_input.clone()).contains("`prompt`"));
    assert!(error::<QueenRequest>(no_input).contains("`prompt`"));

    let backend = json!({"operation": "worker_spawn", "model": MODEL, "worker": "tpu"});
    assert!(error::<HiveOperation>(backend).contains("unknown variant `tpu`"));
}

#[test]
fn each_daemon_takes_only_its_own_requests() {
    let infer = json!({"operation": "infer", "hive_id": "localhost", "model": MODEL, "prompt": "Hi"});
    assert!(error::<HiveOperation>(infer).contains("missing field `worker_id`"));
    assert!(error::<WorkerRequest>(json!({"operation": "model_list"})).contains("unknown variant `model_list`"));
}

#[test]
fn an_inference_keeps_its_settings_from_queen_to_hive_to_worker() {
    let body = json!({
        "operation": "infer", "hive_id": "localhost", "model": MODEL, "prompt": "Hi",
        "max_tokens": 20, "temperature": 0.5, "top_p": 0.25, "top_k": 40, "repetition_penalty": 1.5, "seed": 7,
        "stop": ["\n"]
    });
    let QueenRequest::Infer { request, hive_id, worker_id } = serde_json::from_value(body.clone()).unwrap() else {
        panic!("not an inference");
    };
    assert_eq!((hive_id.as_deref(), worker_id), (Some("localhost"), None));
    assert_eq!(request.input, Input::Prompt { prompt: "Hi".into() });
    let mut sent = body;
    sent.as_object_mut().unwrap().remove("hive_id");
    assert_eq!(serde_json::to_value(WorkerRequest::Infer(request.clone())).unwrap(), sent);

    let operation = HiveOperation::Infer { worker_id: "cpu0-1a2b".into(), request };
    sent.as_object_mut().unwrap().remove("operation");
    let sent = json!({"operation": "infer", "worker_id": "cpu0-1a2b", "request": sent});
    assert_eq!(serde_json::to_value(&operation).unwrap(), sent);
    assert_eq!(serde_json::from_value::<HiveOperation>(sent).unwrap(), operation);
}

#[test]
fn an_inference_sends_only_what_was_asked() {
    let body = json!({"operation": "infer", "model": MODEL, "messages": [{"role": "user", "content": "Hi"}]});
    let request: WorkerRequest = serde_json::from_value(body.clone()).unwrap();
    assert_eq!(serde_json::to_value(request).unwrap(), body);

    let body = json!({"operation": "infer", "model": MODEL, "prompt": "Hi", "stop": ["\n"], "worker_id": "w"});
    let request: QueenRequest = serde_json::from_value(body.clone()).unwrap();
    assert_eq!(serde_json::to_value(request).unwrap(), body);
}

#[test]
fn a_backend_has_one_spelling() {
    for backend in Backend::ALL {
        assert_eq!(backend.to_string().parse(), Ok(backend));
        assert_eq!(serde_json::to_value(backend).unwrap(), json!(backend.to_string()));
    }
    assert_eq!(
        "gpu".parse::<Backend>().unwrap_err().to_string(),
        "unknown backend 'gpu', expected one of: cpu, cuda, metal, rocm"
    );
}
