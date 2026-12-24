//! The bodies that other programs send must keep parsing, and a wrong one must say what is wrong with it.

use rbee_contract::{Backend, HiveOperation, Input, QueenRequest, WorkerRequest};
use serde_json::json;

const MODEL: &str = "Qwen/Qwen2.5-0.5B-Instruct-GGUF";

fn error<T: serde::de::DeserializeOwned>(body: serde_json::Value) -> String {
    serde_json::from_value::<T>(body).err().expect("should be refused").to_string()
}

/// rbee.stream talks to 0.1.x and 0.2 hives alike, so it always sends a hive_id.
#[test]
fn bodies_of_the_live_site_parse() {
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
        // What the keeper and the queen send on, also to a 0.1.x hive.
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
    assert!(error::<HiveOperation>(infer).contains("unknown variant `infer`"));
    assert!(error::<WorkerRequest>(json!({"operation": "model_list"})).contains("unknown variant `model_list`"));
}

/// What a 0.1.1 keeper and queen send.
#[test]
fn inference_of_an_older_sender_parses() {
    let mut body = json!({
        "operation": "infer", "hive_id": "localhost", "model": MODEL, "prompt": "user: Hi\nassistant:",
        "max_tokens": 20, "temperature": 0.5, "top_p": null, "top_k": 40, "device": null, "worker_id": null,
        "stream": true, "messages": null, "stop": [], "seed": 7
    });
    let QueenRequest::Infer { request, hive_id, worker_id } = serde_json::from_value(body.clone()).unwrap() else {
        panic!("not an inference");
    };
    assert_eq!((hive_id.as_deref(), worker_id), (Some("localhost"), None));
    assert_eq!(request.input, Input::Prompt { prompt: "user: Hi\nassistant:".into() });
    let sampling = &request.sampling;
    assert_eq!((sampling.max_tokens, sampling.temperature, sampling.top_p), (Some(20), Some(0.5), None));
    assert_eq!((sampling.top_k, sampling.seed), (Some(40), Some(7)));
    assert_eq!(serde_json::from_value::<WorkerRequest>(body.clone()).unwrap(), WorkerRequest::Infer(request));

    body["messages"] = json!([{"role": "user", "content": "Hi"}]);
    let WorkerRequest::Infer(request) = serde_json::from_value(body).unwrap();
    assert!(matches!(request.input, Input::Messages { messages } if messages[0].content == "Hi"));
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
