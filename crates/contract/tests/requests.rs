//! What the programs send each other parses, and a wrong body says what is wrong with it.

use rbee_contract::{Role, Backend, HiveOperation, Input, QueenRequest, WorkerRequest};
use serde_json::json;

const MODEL: &str = "Qwen/Qwen2.5-0.5B-Instruct-GGUF";

fn error<T: serde::de::DeserializeOwned>(body: serde_json::Value) -> String {
    serde_json::from_value::<T>(body).err().expect("should be refused").to_string()
}

#[test]
fn a_hive_gets_an_operation_with_only_what_was_asked() {
    let cases = [
        (json!({"operation": "model_list"}), HiveOperation::ModelList),
        (json!({"operation": "model_download", "model": MODEL}), HiveOperation::ModelDownload { model: MODEL.into() }),
        (
            json!({"operation": "worker_spawn", "model": MODEL, "worker": "cuda", "device": 1, "context": 2048}),
            HiveOperation::WorkerSpawn {
                model: MODEL.into(),
                worker: Some(Backend::Cuda),
                device: Some(1),
                context: Some(2048),
            },
        ),
        (
            json!({"operation": "worker_spawn", "model": MODEL}),
            HiveOperation::WorkerSpawn { model: MODEL.into(), worker: None, device: None, context: None },
        ),
        (json!({"operation": "worker_install", "backend": "cuda"}), HiveOperation::WorkerInstall { backend: Backend::Cuda }),
        (json!({"operation": "worker_remove", "backend": "cpu"}), HiveOperation::WorkerRemove { backend: Backend::Cpu }),
    ];
    for (body, operation) in cases {
        assert_eq!(serde_json::from_value::<HiveOperation>(body.clone()).unwrap(), operation);
        assert_eq!(serde_json::to_value(operation).unwrap(), body);
    }
}

#[test]
fn a_wrong_request_names_what_is_wrong() {
    let unknown = json!({"operation": "model_dowload"});
    assert!(error::<HiveOperation>(unknown.clone()).contains("unknown variant `model_dowload`"));
    assert!(error::<WorkerRequest>(unknown).contains("unknown variant `model_dowload`"));

    assert!(error::<HiveOperation>(json!({"operation": "worker_spawn"})).contains("missing field `model`"));
    assert!(error::<QueenRequest>(json!({"operation": "infer", "prompt": "Hi"})).contains("missing field `model`"));
    assert!(error::<QueenRequest>(json!({"model": MODEL, "prompt": "Hi"})).contains("missing field `operation`"));

    assert!(error::<WorkerRequest>(json!({"operation": "infer", "prompt": "Hi"})).contains("missing field `model`"));
    let no_input = json!({"operation": "infer", "model": MODEL});
    assert!(error::<WorkerRequest>(no_input.clone()).contains("`prompt`"));
    assert!(error::<QueenRequest>(no_input).contains("`prompt`"));

    assert!(error::<HiveOperation>(json!({"operation": "worker_install"})).contains("missing field `backend`"));
    let backend = json!({"operation": "worker_spawn", "model": MODEL, "worker": "tpu"});
    assert!(error::<HiveOperation>(backend).contains("unknown variant `tpu`"));
}

#[test]
fn each_daemon_takes_only_its_own_requests() {
    let infer = json!({"operation": "infer", "hive_id": "localhost", "model": MODEL, "prompt": "Hi"});
    assert!(error::<HiveOperation>(infer).contains("missing field `worker_id`"));
    assert!(error::<WorkerRequest>(json!({"operation": "model_list"})).contains("unknown variant `model_list`"));
    for operation in ["model_list", "worker_spawn", "anything"] {
        let body = json!({"operation": operation, "hive_id": "gpu", "model": MODEL});
        assert_eq!(serde_json::from_value::<QueenRequest>(body).unwrap(), QueenRequest::Other);
    }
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
fn a_message_is_of_a_role_that_templates_know() {
    for role in Role::ALL {
        assert_eq!(serde_json::to_value(role).unwrap(), json!(role.as_str()));
    }
    let body = json!({"operation": "infer", "model": MODEL, "messages": [{"role": "developer", "content": "Hi"}]});
    let error = serde_json::from_value::<QueenRequest>(body).unwrap_err().to_string();
    assert!(error.contains("role, which is system, user or assistant"), "{error}");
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
