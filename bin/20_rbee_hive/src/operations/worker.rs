//! Worker operations: the catalog of workers and the installed workers

use anyhow::{Context, Result};
use rbee_contract::{
    Backend, CatalogWorker, CatalogWorkers, ErrorCode, InstalledWorker, InstalledWorkers, JobError,
};
use rbee_daemon::Source;
use rbee_hive_artifact_catalog::ArtifactCatalog; // Needed for trait methods
use rbee_hive_worker_catalog::{Platform, WorkerBinary, WorkerCatalog};
use rbee_jobs::JobCtx;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

/// The settings of the hive that are for its workers
pub(crate) struct WorkerSettings {
    /// Address of the worker catalog, without a slash at the end
    pub(crate) catalog_url: String,
    /// Build a worker from source also when the catalog has the program
    pub(crate) from_source: bool,
    /// The hive's PATH, where a worker program can be too
    pub(crate) path: String,
    /// The hive's LD_LIBRARY_PATH, for CUDA
    pub(crate) library_path: String,
    /// The hive's RUST_LOG, which can be in its file
    pub(crate) log: Option<String>,
}

impl WorkerSettings {
    pub(crate) fn read(source: &Source) -> Self {
        let catalog_url = source.get("WORKER_CATALOG_URL").unwrap_or("https://gwc.rbee.stream");
        Self {
            catalog_url: catalog_url.trim_end_matches('/').to_string(),
            from_source: source.get("RBEE_WORKER_BUILD").is_some_and(|build| build.eq_ignore_ascii_case("source")),
            path: source.get("PATH").unwrap_or_default().to_string(),
            library_path: source.get("LD_LIBRARY_PATH").unwrap_or_default().to_string(),
            log: source.get("RUST_LOG").map(str::to_string),
        }
    }
}

fn not_found(message: String) -> anyhow::Error {
    JobError::new(ErrorCode::NotFound, message).into()
}

// ============================================================================
// WORKER CATALOG OPERATIONS
// ============================================================================

/// The worker catalog's answer for `path`
async fn ask_catalog(path: &str, settings: &WorkerSettings) -> Result<reqwest::Response> {
    let url = format!("{}{path}", settings.catalog_url);
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(30)).build()?;
    client.get(&url).send().await.with_context(|| format!("Failed to query the worker catalog at {url}"))
}

async fn catalog_json(response: reqwest::Response) -> Result<Value> {
    let response = response.error_for_status().context("The worker catalog refused the request")?;
    response.json().await.context("Failed to parse the worker catalog's answer")
}

/// List the workers that the worker catalog offers
pub(crate) async fn catalog_list(settings: &WorkerSettings) -> Result<CatalogWorkers> {
    let catalog = catalog_json(ask_catalog("/workers", settings).await?).await?;
    let workers = catalog["workers"].as_array().map(|workers| workers.iter().map(catalog_worker).collect());
    Ok(CatalogWorkers { workers: workers.unwrap_or_default() })
}

fn catalog_worker(worker: &Value) -> CatalogWorker {
    let text = |key: &str| worker[key].as_str().unwrap_or_default().to_string();
    let variants = worker["variants"].as_array().into_iter().flatten();
    let platforms: BTreeSet<&str> =
        variants.flat_map(|v| v["platforms"].as_array().into_iter().flatten()).filter_map(Value::as_str).collect();
    CatalogWorker {
        id: text("id"),
        name: text("name"),
        platforms: Vec::from_iter(platforms).join(", "),
        description: text("description"),
    }
}

/// Show one worker of the worker catalog, as the catalog describes it
pub(crate) async fn catalog_get(worker_id: &str, settings: &WorkerSettings) -> Result<Value> {
    let response = ask_catalog(&format!("/workers/{worker_id}"), settings).await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(not_found(format!("Worker '{worker_id}' not found in catalog")));
    }
    catalog_json(response).await
}

fn installed(worker: &WorkerBinary) -> InstalledWorker {
    InstalledWorker {
        id: worker.id.clone(),
        name: worker.id.clone(),
        worker_type: format!("{:?}", worker.backend),
        platform: format!("{:?}", worker.platform),
        version: worker.version.clone(),
        size: worker.size,
        path: worker.path.display().to_string(),
        added_at: worker.added_at.to_rfc3339(),
    }
}

/// Show one installed worker
pub(crate) fn installed_get(worker_id: &str, catalog: &WorkerCatalog) -> Result<InstalledWorker> {
    let workers = catalog.list();
    let worker = workers.iter().find(|w| w.id == worker_id);
    worker.map(installed).ok_or_else(|| not_found(format!("Worker '{worker_id}' is not installed")))
}

/// Install a worker from the worker catalog
pub(crate) async fn install(
    worker_id: &str,
    settings: &WorkerSettings,
    catalog: Arc<WorkerCatalog>,
    job: &JobCtx,
) -> Result<()> {
    crate::worker_install::handle_worker_install(worker_id, settings, catalog, job).await
}

/// Remove an installed worker
pub(crate) fn remove(worker_id: &str, catalog: &WorkerCatalog) -> Result<()> {
    if !catalog.contains(worker_id) {
        return Err(not_found(format!("Worker '{worker_id}' is not installed")));
    }
    catalog.remove(worker_id)
}

/// List the installed workers
pub(crate) fn list_installed(catalog: &WorkerCatalog) -> InstalledWorkers {
    InstalledWorkers { workers: catalog.list().iter().map(installed).collect() }
}

/// Find the program of the worker `catalog_id` for `backend`, installing it if missing: first a binary
/// already on this machine (e.g. built with cargo), else the worker catalog's build.
pub(crate) async fn ensure_worker_binary(
    catalog_id: &str,
    backend: Backend,
    settings: &WorkerSettings,
    worker_catalog: Arc<WorkerCatalog>,
    job: &JobCtx,
) -> Result<WorkerBinary> {
    crate::worker_install::refuse_unsupported(backend)?;
    if let Some(binary) = worker_catalog
        .find_by_backend_and_platform(backend, Platform::current())
        .filter(|b| b.path.exists())
    {
        return Ok(binary);
    }

    job.progress(format!("📦 No {backend} worker installed on this machine yet. Installing it first..."));

    if let Some(path) = find_local_worker_binary(catalog_id, backend, &settings.path) {
        job.progress(format!("✓ Found {} on this machine", path.display()));
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let id = format!("{}-{}-local-{:?}", catalog_id, backend, Platform::current()).to_lowercase();
        let binary = WorkerBinary::new(id, backend, Platform::current(), path, size, "local".to_string());
        worker_catalog.add(binary.clone())?;
        return Ok(binary);
    }

    crate::worker_install::install_worker(catalog_id, backend, settings, worker_catalog.clone(), job)
        .await
        .with_context(|| format!("Could not install the {backend} worker"))?;

    worker_catalog
        .find_by_backend_and_platform(backend, Platform::current())
        .ok_or_else(|| anyhow::anyhow!("Worker install finished but no {} worker is in the catalog", backend))
}

/// Look for an already-built worker binary for `backend`: `<catalog_id>-<backend>`
/// in ~/.local/bin, /usr/local/bin, PATH, and the cargo target directory next to this hive binary.
fn find_local_worker_binary(catalog_id: &str, backend: Backend, path: &str) -> Option<PathBuf> {
    let name = format!("{}-{}", catalog_id, backend);

    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(home) = std::env::home_dir() {
        dirs.push(home.join(".local/bin"));
    }
    dirs.push(PathBuf::from("/usr/local/bin"));
    dirs.extend(std::env::split_paths(path));
    // Dev: target/debug/rbee-hive next to target/debug/llm-worker-rbee-cpu
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)) {
        dirs.push(exe_dir.clone());
        if let Some(target) = exe_dir.parent() {
            dirs.push(target.join("release"));
            dirs.push(target.join("debug"));
        }
    }

    dirs.into_iter().map(|dir| dir.join(&name)).find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_catalog_worker_has_the_platforms_of_its_variants() {
        let worker = catalog_worker(&serde_json::json!({
            "id": "w", "name": "W", "description": "d",
            "variants": [{"platforms": ["linux", "macos"]}, {"platforms": ["linux"]}]
        }));
        assert_eq!(worker.platforms, "linux, macos");
    }
}
