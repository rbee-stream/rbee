//! Starts the job for an operation

use crate::models::Models;
use crate::workers::Workers;
use rbee_contract::{HiveOperation, JobError, WorkerList};
use rbee_jobs::{JobCtx, Jobs, Policy};
use serde_json::{to_value, Value};

/// What the operations work with
#[derive(Clone)]
pub(crate) struct HiveState {
    pub(crate) models: Models,
    pub(crate) workers: Workers,
}

#[cfg(test)]
impl HiveState {
    /// A hive that keeps everything in `dir`
    pub(crate) fn in_folder(dir: &std::path::Path) -> Self {
        let settings = crate::workers::WorkerSettings { path: dir.display().to_string(), log: None, sleep_after: None };
        let builds = Self::builds_in_folder(dir);
        let hub = crate::huggingface::HuggingFace::new("http://127.0.0.1:1".parse().unwrap(), None).unwrap();
        let models = Models::new(dir.join("models"), hub).unwrap();
        Self {
            workers: Workers::new(&dir.join("state"), models.clone(), builds, settings).unwrap(),
            models,
        }
    }

    /// Programs in `dir` for a hive on Linux, without a release to reach
    pub(crate) fn builds_in_folder(dir: &std::path::Path) -> crate::worker_builds::WorkerBuilds {
        crate::worker_builds::WorkerBuilds {
            beside: dir.join("beside"),
            folder: dir.join("workers"),
            release_url: "http://127.0.0.1:1".into(),
            platform: crate::worker_builds::Platform { os: "linux", arch: "x86_64", avx2: true },
            library_path: "/made/up".into(),
            http: crate::download::client().build().unwrap(),
            locks: Default::default(),
            asked: Default::default(),
            asking: Default::default(),
            changed: Default::default(),
        }
    }
}

/// Start the job for `operation`, or give the one that already downloads the same model. Only an answer needs its reader.
pub(crate) fn accept(jobs: &Jobs, hive: &HiveState, operation: HiveOperation) -> Result<String, JobError> {
    let (hive, all) = (hive.clone(), jobs.clone());
    let policy = match operation {
        HiveOperation::ModelDownload { model } => {
            return hive.models.download(jobs, &model, move |id| hive.workers.users_of(id));
        }
        HiveOperation::Infer { .. } => Policy::WhileWatched,
        _ => Policy::ToEnd,
    };
    jobs.start(policy, move |job| run(operation, hive, all, job))
}

async fn run(operation: HiveOperation, hive: HiveState, jobs: Jobs, job: JobCtx) -> anyhow::Result<Value> {
    let HiveState { models, workers } = hive;
    Ok(match operation {
        HiveOperation::ModelDownload { .. } => unreachable!("`accept` starts it"),
        HiveOperation::ModelList => to_value(models.list(|id| workers.users_of(id)))?,
        HiveOperation::ModelDelete { id } => to_value(models.delete(&jobs, &id, |id| workers.users_of(id)).await?)?,
        HiveOperation::WorkerSpawn { model, worker, device, context } => {
            to_value(workers.spawn(&model, worker, device, context, &job).await?)?
        }
        HiveOperation::WorkerList => to_value(WorkerList { workers: workers.changes().workers() })?,
        HiveOperation::WorkerStop { worker_id } => to_value(workers.stop(&worker_id).await?)?,
        HiveOperation::Infer { worker_id, request } => workers.infer(&worker_id, request, &job).await?,
        HiveOperation::WorkerInstall { backend } => to_value(workers.install(backend, &job).await?)?,
        HiveOperation::WorkerListInstalled => to_value(workers.installed())?,
        HiveOperation::WorkerRemove { backend } => to_value(workers.uninstall(backend)?)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbee_contract::{ErrorCode, InstalledWorkers, ModelList};
    use rbee_jobs::{ClientError, JobClient};
    use serde::de::DeserializeOwned;
    use serde_json::json;

    async fn result<T: DeserializeOwned>(client: &JobClient, operation: Value) -> Result<T, ClientError> {
        client.start(&operation).await?.finish(|_| ()).await
    }

    #[tokio::test]
    async fn operations_answer_with_their_result_type() {
        let dir = tempfile::tempdir().unwrap();
        let hive = HiveState::in_folder(dir.path());
        let jobs = Jobs::default();
        let routes = rbee_jobs::routes(jobs.clone(), move |operation| accept(&jobs, &hive, operation));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = JobClient {
            http: JobClient::http(),
            base_url: format!("http://{}", listener.local_addr().unwrap()),
            token: None,
            name: "hive".into(),
            update: "update".into(),
        };
        let router = routes.layer(rbee_jobs::protocol_layer());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

        let models: ModelList = result(&client, json!({"operation": "model_list"})).await.unwrap();
        assert_eq!(models.models, []);
        let workers: InstalledWorkers = result(&client, json!({"operation": "worker_list_installed"})).await.unwrap();
        assert_eq!(workers.workers, []);
        let running: WorkerList = result(&client, json!({"operation": "worker_list"})).await.unwrap();
        assert_eq!(running.workers, []);

        let code = |error: ClientError| match error {
            ClientError::Failed(error) => error.code,
            ClientError::Refused { status: 400, .. } => ErrorCode::InvalidRequest,
            other => panic!("{other:?}"),
        };
        for (operation, expected) in [
            (json!({"operation": "model_delete", "id": "org/repo:a.gguf"}), ErrorCode::NotFound),
            (json!({"operation": "model_download", "model": "https://x"}), ErrorCode::InvalidRequest),
            (json!({"operation": "model_download", "model": "../x"}), ErrorCode::InvalidRequest),
            (json!({"operation": "model_download", "model": "a/b:x-1-of-2.gguf"}), ErrorCode::InvalidRequest),
            (json!({"operation": "worker_remove", "backend": "cpu"}), ErrorCode::NotFound),
            (json!({"operation": "worker_spawn", "model": "org/repo", "worker": "cpu"}), ErrorCode::NotFound),
            (json!({"operation": "worker_spawn", "model": "org/repo", "device": 7}), ErrorCode::InvalidRequest),
            (json!({"operation": "worker_spawn", "model": "org/repo", "context": 1}), ErrorCode::InvalidRequest),
            (json!({"operation": "worker_stop", "worker_id": "cpu0-1a2b"}), ErrorCode::NotFound),
            (
                json!({"operation": "infer", "worker_id": "cpu0-1a2b", "request": {"model": "m", "prompt": "Hi"}}),
                ErrorCode::Unavailable,
            ),
        ] {
            assert_eq!(code(result::<Value>(&client, operation.clone()).await.unwrap_err()), expected, "{operation}");
        }

        let removed = result::<Value>(&client, json!({"operation": "rhai_script_list"})).await.unwrap_err();
        assert!(matches!(removed, ClientError::Refused { status: 400, .. }), "{removed:?}");
    }
}
