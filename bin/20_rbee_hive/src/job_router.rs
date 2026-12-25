//! Starts the job for an operation

use crate::operations::model;
use crate::operations::worker::{self, WorkerSettings};
use rbee_contract::{HiveOperation, JobError, WorkerList};
use rbee_hive_model_catalog::ModelCatalog;
use rbee_hive_model_provisioner::ModelProvisioner;
use rbee_hive_worker_catalog::WorkerCatalog;
use crate::workers::Workers;
use rbee_jobs::{JobCtx, Jobs, Policy};
use serde_json::{to_value, Value};
use std::sync::Arc;

/// What the operations work with
#[derive(Clone)]
pub(crate) struct HiveState {
    pub(crate) model_catalog: Arc<ModelCatalog>,
    pub(crate) model_provisioner: Arc<ModelProvisioner>,
    pub(crate) worker_catalog: Arc<WorkerCatalog>,
    pub(crate) settings: Arc<WorkerSettings>,
    pub(crate) workers: Workers,
}

#[cfg(test)]
impl HiveState {
    /// A hive that keeps everything in `dir`
    pub(crate) fn in_folder(dir: &std::path::Path) -> Self {
        let settings = Arc::new(WorkerSettings {
            catalog_url: "http://127.0.0.1:1".into(),
            from_source: false,
            path: dir.display().to_string(),
            library_path: "/made/up".into(),
            log: None,
        });
        let models = Arc::new(ModelCatalog::with_dir(dir.join("models")).unwrap());
        let programs = Arc::new(WorkerCatalog::with_dir(dir.join("workers")).unwrap());
        Self {
            workers: Workers::new(&dir.join("state"), models.clone(), programs.clone(), settings.clone()).unwrap(),
            model_catalog: models,
            model_provisioner: Arc::new(ModelProvisioner::with_cache_dir(dir.join("cache")).unwrap()),
            worker_catalog: programs,
            settings,
        }
    }
}

/// Start the job for `operation`. Only an answer needs its reader.
pub(crate) fn accept(jobs: &Jobs, hive: &HiveState, operation: HiveOperation) -> Result<String, JobError> {
    let hive = hive.clone();
    let policy = match operation {
        HiveOperation::Infer { .. } => Policy::WhileWatched,
        _ => Policy::ToEnd,
    };
    jobs.start(policy, move |job| run(operation, hive, job))
}

async fn run(operation: HiveOperation, hive: HiveState, job: JobCtx) -> anyhow::Result<Value> {
    let HiveState { model_catalog: models, model_provisioner: provisioner, worker_catalog, settings, workers } = hive;
    Ok(match operation {
        HiveOperation::ModelDownload { model } => to_value(model::download(&model, &models, &provisioner, &job).await?)?,
        HiveOperation::ModelList => to_value(model::list(&models))?,
        HiveOperation::ModelGet { id } => to_value(model::get(&id, &models)?)?,
        HiveOperation::ModelDelete { id } => to_value(model::delete(&id, &models)?)?,
        HiveOperation::WorkerSpawn { model, worker, device } => {
            to_value(workers.spawn(&model, worker, device, &job).await?)?
        }
        HiveOperation::WorkerList => to_value(WorkerList { workers: workers.changes().workers() })?,
        HiveOperation::WorkerStop { worker_id } => to_value(workers.stop(&worker_id).await?)?,
        HiveOperation::Infer { worker_id, request } => workers.infer(&worker_id, request, &job).await?,
        HiveOperation::WorkerInstall { worker_id } => to_value(worker::install(&worker_id, &settings, worker_catalog, &job).await?)?,
        HiveOperation::WorkerListInstalled => to_value(worker::list_installed(&worker_catalog))?,
        HiveOperation::WorkerInstalledGet { worker_id } => to_value(worker::installed_get(&worker_id, &worker_catalog)?)?,
        HiveOperation::WorkerRemove { worker_id } => to_value(worker::remove(&worker_id, &worker_catalog)?)?,
        HiveOperation::WorkerCatalogList => to_value(worker::catalog_list(&settings).await?)?,
        HiveOperation::WorkerCatalogGet { worker_id } => worker::catalog_get(&worker_id, &settings).await?,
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
            version: "test",
        };
        let router = routes.layer(rbee_jobs::protocol_layer("test"));
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

        let models: ModelList = result(&client, json!({"operation": "model_list"})).await.unwrap();
        assert_eq!(models.models, []);
        let workers: InstalledWorkers = result(&client, json!({"operation": "worker_list_installed"})).await.unwrap();
        assert_eq!(workers.workers, []);
        let running: WorkerList = result(&client, json!({"operation": "worker_list"})).await.unwrap();
        assert_eq!(running.workers, []);

        let code = |error: ClientError| match error {
            ClientError::Failed(error) => error.code,
            other => panic!("{other:?}"),
        };
        for (operation, expected) in [
            (json!({"operation": "model_get", "id": "org/repo"}), ErrorCode::NotFound),
            (json!({"operation": "model_delete", "id": "org/repo:a.gguf"}), ErrorCode::NotFound),
            (json!({"operation": "model_download", "model": "https://x"}), ErrorCode::InvalidRequest),
            (json!({"operation": "worker_remove", "worker_id": "w"}), ErrorCode::NotFound),
            (json!({"operation": "worker_spawn", "model": "org/repo", "worker": "cpu"}), ErrorCode::NotFound),
            (json!({"operation": "worker_spawn", "model": "org/repo", "device": 7}), ErrorCode::InvalidRequest),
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
