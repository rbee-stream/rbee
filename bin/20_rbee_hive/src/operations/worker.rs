//! Worker operations: the catalog of workers, the installed workers and the running worker processes

use anyhow::Result;
use observability_narration_core::{n, sse_sink::emit_data};
use rbee_contract::{Backend, CatalogWorker, InstalledWorker, InstalledWorkers, WorkerSpawned};
use rbee_hive_artifact_catalog::ArtifactCatalog; // Needed for trait methods
use rbee_hive_model_catalog::ModelCatalog;
use rbee_hive_worker_catalog::{Platform, WorkerBinary, WorkerCatalog};
use std::path::PathBuf;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

// ============================================================================
// WORKER CATALOG OPERATIONS
// ============================================================================

/// List the workers that the worker catalog offers
pub async fn catalog_list() -> Result<()> {
    n!("worker_catalog_list_start", "📋 Listing available workers from catalog");
    
    // Query the worker catalog (WORKER_CATALOG_URL, default https://gwc.rbee.stream)
    let catalog_url = format!("{}/workers", env_config::worker_catalog_url().trim_end_matches('/'));
    n!("worker_catalog_query", "🌐 Querying Hono catalog at {}", catalog_url);
    
    match reqwest::get(&catalog_url).await {
        Ok(response) => {
            match response.json::<serde_json::Value>().await {
                Ok(catalog_data) => {
                    let empty_vec = vec![];
                    let workers = catalog_data["workers"]
                        .as_array()
                        .unwrap_or(&empty_vec);
                    
                    n!("worker_catalog_list_ok", "✅ Listed {} available workers from catalog", workers.len());
                    
                    // Create simplified, user-friendly table with only essential info
                    let simplified = workers
                        .iter()
                        .map(|w| serde_json::to_value(catalog_worker(w)))
                        .collect::<Result<Vec<_>, _>>()?;
                    
                    n!("worker_catalog_list_table", table: &simplified);
                    Ok(())
                }
                Err(e) => {
                    n!("worker_catalog_list_parse_error", "❌ Failed to parse catalog response: {}", e);
                    Err(anyhow::anyhow!("Failed to parse catalog response: {}", e))
                }
            }
        }
        Err(e) => {
            n!("worker_catalog_list_error", "❌ Failed to query Hono catalog: {}", e);
            n!("worker_catalog_list_hint", "💡 Make sure Hono catalog server is running on port 8787");
            Err(anyhow::anyhow!("Failed to query Hono catalog at {}: {}", catalog_url, e))
        }
    }
}

fn catalog_worker(worker: &serde_json::Value) -> CatalogWorker {
    let text = |key: &str| worker[key].as_str().unwrap_or_default().to_string();
    let platforms = worker["platforms"].as_array().map(|p| p.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>());
    CatalogWorker {
        id: text("id"),
        name: text("name"),
        platforms: platforms.map_or_else(|| "unknown".to_string(), |p| p.join(", ")),
        description: text("description"),
    }
}

/// Show one worker of the worker catalog
pub async fn catalog_get(worker_id: &str) -> Result<()> {
    n!("worker_catalog_get_start", "🔍 Getting worker '{}' from catalog", worker_id);
    
    // Query Hono catalog server for specific worker
    let catalog_url = format!("{}/workers/{}", env_config::worker_catalog_url().trim_end_matches('/'), worker_id);
    n!("worker_catalog_get_query", "🌐 Querying Hono catalog at {}", catalog_url);
    
    match reqwest::get(&catalog_url).await {
        Ok(response) => {
            if response.status().is_success() {
                match response.json::<serde_json::Value>().await {
                    Ok(worker_data) => {
                        n!("worker_catalog_get_ok", "✅ Found worker '{}' in catalog", worker_id);
                        n!("worker_catalog_get_json", "{}", worker_data.to_string());
                        Ok(())
                    }
                    Err(e) => {
                        n!("worker_catalog_get_parse_error", "❌ Failed to parse worker data: {}", e);
                        Err(anyhow::anyhow!("Failed to parse worker data: {}", e))
                    }
                }
            } else if response.status().as_u16() == 404 {
                n!("worker_catalog_get_not_found", "❌ Worker '{}' not found in catalog", worker_id);
                Err(anyhow::anyhow!("Worker '{}' not found in catalog", worker_id))
            } else {
                n!("worker_catalog_get_error", "❌ Catalog server returned status: {}", response.status());
                Err(anyhow::anyhow!("Catalog server returned status: {}", response.status()))
            }
        }
        Err(e) => {
            n!("worker_catalog_get_error", "❌ Failed to query Hono catalog: {}", e);
            n!("worker_catalog_get_hint", "💡 Make sure Hono catalog server is running on port 8787");
            Err(anyhow::anyhow!("Failed to query Hono catalog at {}: {}", catalog_url, e))
        }
    }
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
pub fn installed_get(worker_id: &str, catalog: &WorkerCatalog) -> Result<()> {
    n!("worker_installed_get_start", "🔍 Getting installed worker '{}'", worker_id);

    let workers = catalog.list();
    let worker = workers.iter().find(|w| w.id == worker_id)
        .ok_or_else(|| anyhow::anyhow!("Worker '{}' not found in catalog", worker_id))?;

    n!("worker_installed_get_ok", "✅ Found installed worker '{}'", worker_id);
    n!("worker_installed_get_json", "{}", serde_json::to_string(&installed(worker))?);
    Ok(())
}

/// Install a worker from the worker catalog
pub async fn install(worker_id: String, catalog: Arc<WorkerCatalog>, cancel_token: CancellationToken) -> Result<()> {
    n!("worker_install_start", "📦 Installing worker '{}'", worker_id);
    crate::worker_install::handle_worker_install(worker_id.clone(), catalog, cancel_token).await?;
    n!("worker_install_complete", "✅ Worker '{}' installation complete", worker_id);
    Ok(())
}

/// Remove an installed worker
pub fn remove(worker_id: &str, catalog: &WorkerCatalog) -> Result<()> {
    n!("worker_remove_start", "🗑️  Removing worker '{}'", worker_id);

    if !catalog.contains(worker_id) {
        n!("worker_remove_not_found", "❌ Worker '{}' not found in catalog", worker_id);
        return Err(anyhow::anyhow!("Worker '{}' not found in catalog", worker_id));
    }
    catalog.remove(worker_id)?;

    n!("worker_remove_ok", "✅ Worker '{}' removed from catalog", worker_id);
    Ok(())
}

/// List the installed workers
pub fn list_installed(catalog: &WorkerCatalog) -> Result<()> {
    n!("worker_list_installed_start", "📋 Listing installed workers");

    let result = InstalledWorkers { workers: catalog.list().iter().map(installed).collect() };

    n!("worker_list_installed_count", "Found {} installed workers", result.workers.len());
    n!("worker_list_installed_ok", "✅ Listed {} installed workers", result.workers.len());
    n!("worker_list_installed_json", "{}", serde_json::to_string(&result)?);
    Ok(())
}

/// Start a worker that serves `model`, installing the worker first when this machine has none
#[allow(clippy::too_many_arguments)]
pub async fn spawn(
    model: &str,
    backend: Option<Backend>,
    device: Option<u32>,
    worker_catalog: Arc<WorkerCatalog>,
    model_catalog: &ModelCatalog,
    port_assigner: &port_assigner::PortAssigner,
    job_id: &str,
    cancel_token: CancellationToken,
) -> Result<()> {
    use lifecycle_local::{start_daemon, HttpDaemonConfig, StartConfig};

    let (backend, device) = crate::devices::choose(backend, device, crate::devices::detect).await?;
    n!("worker_spawn_start", "🚀 Spawning worker '{}' with model '{}' on device {}", backend, model, device);

    // The worker loads the model file the hive downloaded
    let model = super::model::find(model, model_catalog)?;

    // Install the worker binary first if this machine has none for this backend
    let binary_path = ensure_worker_binary(backend, worker_catalog, cancel_token).await?.path;
    n!("worker_spawn_binary", "🔧 Using worker binary {}", binary_path.display());

    // Allocate port dynamically using PortAssigner
    let port = port_assigner.assign()
        .ok_or_else(|| anyhow::anyhow!("No ports available (all 8080-9999 in use)"))?;
    
    n!("worker_spawn_port", "📍 Assigned port {} to worker", port);
    
    let worker_id = format!("worker-{}-{}", backend, port);
    let args = worker_args(&binary_path, &worker_id, &model.path, &model.id, backend, device, port);

    // Start worker with monitoring
    // Health-check the worker on the address it listens on (see RBEE_WORKER_BIND_ADDR)
    let worker_ip = env_config::worker_bind_addr(port).ip();
    let worker_host = if worker_ip.is_unspecified() { "127.0.0.1".to_string() } else { worker_ip.to_string() };
    let base_url = format!("http://{}:{}", worker_host, port);
    let mut daemon_config = HttpDaemonConfig::new(&worker_id, format!("{}/health", base_url))
        .with_args(args)
        .with_monitor_group("llm")
        .with_monitor_instance(port.to_string());
    daemon_config.binary_path = Some(binary_path);
    
    let config = StartConfig {
        daemon_config,
        job_id: Some(job_id.to_string()),
    };

    let pid = start_daemon(config).await?;

    n!(
        "worker_spawn_complete",
        "✅ Worker '{}' spawned (PID: {}, port: {})",
        worker_id,
        pid,
        port
    );
    emit_data(job_id, "worker_spawn", serde_json::to_value(WorkerSpawned { worker_id })?);
    Ok(())
}

/// Catalog id of the LLM worker in the global worker catalog
const LLM_WORKER_CATALOG_ID: &str = "llm-worker-rbee";

/// Find the worker binary for `backend`, installing it if missing: first a binary
/// already on this machine (e.g. built with cargo), else the worker catalog's build.
async fn ensure_worker_binary(
    backend: Backend,
    worker_catalog: Arc<WorkerCatalog>,
    cancel_token: CancellationToken,
) -> Result<WorkerBinary> {
    crate::worker_install::refuse_unsupported(backend)?;
    if let Some(binary) = worker_catalog
        .find_by_backend_and_platform(backend, Platform::current())
        .filter(|b| b.path.exists())
    {
        return Ok(binary);
    }

    n!("worker_spawn_install", "📦 No {} worker installed on this machine yet. Installing it first...", backend);

    if let Some(path) = find_local_worker_binary(backend) {
        n!("worker_spawn_found_local", "✓ Found {} on this machine", path.display());
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let id = format!("{}-{}-local-{:?}", LLM_WORKER_CATALOG_ID, backend, Platform::current()).to_lowercase();
        let binary = WorkerBinary::new(id, backend, Platform::current(), path, size, "local".to_string());
        worker_catalog.add(binary.clone())?;
        n!("worker_spawn_install_ok", "✅ {} worker registered", backend);
        return Ok(binary);
    }

    crate::worker_install::install_worker(LLM_WORKER_CATALOG_ID, backend, worker_catalog.clone(), cancel_token)
        .await
        .map_err(|e| anyhow::anyhow!("Could not install the {} worker: {}", backend, e))?;

    worker_catalog
        .find_by_backend_and_platform(backend, Platform::current())
        .ok_or_else(|| anyhow::anyhow!("Worker install finished but no {} worker is in the catalog", backend))
}

/// Look for an already-built LLM worker binary for `backend`: `llm-worker-rbee-<backend>`
/// (or `llm-worker-rbee` for cpu) in ~/.local/bin, /usr/local/bin, PATH, and the cargo
/// target directory next to this hive binary.
fn find_local_worker_binary(backend: Backend) -> Option<PathBuf> {
    let mut names = vec![format!("{}-{}", LLM_WORKER_CATALOG_ID, backend)];
    if backend == Backend::Cpu {
        names.push(LLM_WORKER_CATALOG_ID.to_string());
    }

    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(PathBuf::from(home).join(".local").join("bin"));
    }
    dirs.push(PathBuf::from("/usr/local/bin"));
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    // Dev: target/debug/rbee-hive next to target/debug/llm-worker-rbee-cpu
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)) {
        dirs.push(exe_dir.clone());
        if let Some(target) = exe_dir.parent() {
            dirs.push(target.join("release"));
            dirs.push(target.join("debug"));
        }
    }

    names
        .iter()
        .flat_map(|name| dirs.iter().map(move |dir| dir.join(name)))
        .find(|p| p.is_file())
}

/// Command-line arguments for the worker binary (see bin/30_llm_worker_rbee/src/bin/*.rs
/// and src/main.rs; each binary takes a slightly different set).
fn worker_args(
    binary_path: &std::path::Path,
    worker_id: &str,
    model_path: &std::path::Path,
    model_ref: &str,
    backend: Backend,
    device: u32,
    port: u16,
) -> Vec<String> {
    let binary_name = binary_path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let mut args = vec![
        "--worker-id".to_string(),
        worker_id.to_string(),
        "--model".to_string(),
        model_path.display().to_string(),
        "--port".to_string(),
        port.to_string(),
        // A worker of 0.1.1 does not start without --hive-url; newer ones ignore it
        "--hive-url".to_string(),
        env_config::hive_url(),
    ];
    // The hive reports this id to the queen, which matches inference requests against it
    args.extend(["--model-ref".to_string(), format!("hf:{}", model_ref)]);
    match binary_name {
        n if n.ends_with("-cuda") => args.extend(["--cuda-device".to_string(), device.to_string()]),
        n if n.ends_with("-metal") => args.extend(["--metal-device".to_string(), device.to_string()]),
        n if n.ends_with("-rocm") => args.extend(["--rocm-device".to_string(), device.to_string()]),
        n if n.ends_with("-cpu") => {}
        // Multi-backend llm-worker-rbee
        _ => args.extend([
            "--backend".to_string(),
            backend.to_string(),
            "--device".to_string(),
            device.to_string(),
        ]),
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn worker_args_match_each_binary() {
        let model = Path::new("/models/q.gguf");
        let cpu = worker_args(Path::new("/bin/llm-worker-rbee-cpu"), "w", model, "Qwen/X", Backend::Cpu, 0, 8080);
        assert!(cpu.windows(2).any(|w| w == ["--model-ref", "hf:Qwen/X"]));
        assert!(cpu.windows(2).any(|w| w == ["--model", "/models/q.gguf"]));
        assert!(!cpu.contains(&"--queen-url".to_string()));
        assert!(cpu.contains(&"--hive-url".to_string()));

        let cuda = worker_args(Path::new("/bin/llm-worker-rbee-cuda"), "w", model, "Qwen/X", Backend::Cuda, 1, 8080);
        assert!(cuda.windows(2).any(|w| w == ["--cuda-device", "1"]));
        assert!(cuda.windows(2).any(|w| w == ["--model-ref", "hf:Qwen/X"]));

        let rocm = worker_args(Path::new("/bin/llm-worker-rbee-rocm"), "w", model, "Qwen/X", Backend::Rocm, 2, 8080);
        assert!(rocm.windows(2).any(|w| w == ["--rocm-device", "2"]));
        assert!(!rocm.contains(&"--backend".to_string()));

        let generic = worker_args(Path::new("/bin/llm-worker-rbee"), "w", model, "Qwen/X", Backend::Cpu, 0, 8080);
        assert!(generic.windows(2).any(|w| w == ["--backend", "cpu"]));
        assert!(generic.windows(2).any(|w| w == ["--device", "0"]));
    }
}

// ============================================================================
// WORKER PROCESS OPERATIONS
// ============================================================================

/// List the running worker processes
pub async fn process_list() -> Result<()> {
    n!("worker_proc_list_start", "📋 Listing worker processes");

    // Use ps to list worker processes
    let output = tokio::process::Command::new("ps")
        .args(&["aux"])
        .output()
        .await
        .map_err(|e| anyhow::anyhow!("Failed to run ps: {}", e))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let worker_lines: Vec<_> = stdout
        .lines()
        .filter(|line| line.contains("llm-worker") || line.contains("worker-rbee"))
        .collect();

    n!("worker_proc_list_result", "Found {} worker process(es)", worker_lines.len());

    if worker_lines.is_empty() {
        n!("worker_proc_list_empty", "No worker processes found");
    } else {
        for line in worker_lines {
            n!("worker_proc_list_entry", "  {}", line);
        }
    }
    Ok(())
}

/// Show one worker process
pub async fn process_get(pid: u32) -> Result<()> {
    n!("worker_proc_get_start", "🔍 Getting worker process PID {}", pid);

    // Use ps to get specific process
    let output = tokio::process::Command::new("ps")
        .args(&["-p", &pid.to_string(), "-o", "pid,command"])
        .output()
        .await
        .map_err(|e| anyhow::anyhow!("Failed to run ps: {}", e))?;

    if !output.status.success() {
        return Err(anyhow::anyhow!("Process {} not found", pid));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    n!("worker_proc_get_found", "✅ PID {}: {}", pid, stdout.trim());
    Ok(())
}

/// True if `pid` is a running rbee worker (its executable name contains "worker-rbee").
#[cfg(unix)]
async fn is_worker_process(pid: i32) -> bool {
    let Ok(output) = tokio::process::Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "comm="])
        .output()
        .await
    else {
        return false;
    };
    output.status.success() && String::from_utf8_lossy(&output.stdout).contains("worker-rbee")
}

/// Stop a worker process
pub async fn process_delete(pid: u32) -> Result<()> {
    n!("worker_proc_del_start", "🗑️  Deleting worker process PID {}", pid);

    // Kill process using SIGTERM
    #[cfg(unix)]
    {
        use nix::sys::signal::{kill, Signal};
        use nix::unistd::Pid;

        // Only signal a single, real worker process. pid 0 and negative pids
        // (u32 values above i32::MAX) would signal whole process groups.
        let raw = i32::try_from(pid).ok().filter(|p| *p > 1).ok_or_else(|| {
            anyhow::anyhow!("Refusing to kill PID {}: not a valid worker PID", pid)
        })?;
        if !is_worker_process(raw).await {
            return Err(anyhow::anyhow!("Refusing to kill PID {}: not an rbee worker process", pid));
        }

        let pid_nix = Pid::from_raw(raw);
        match kill(pid_nix, Signal::SIGTERM) {
            Ok(_) => {
                n!("worker_proc_del_sigterm", "Sent SIGTERM to PID {}", pid);
                // Wait briefly for graceful shutdown
                tokio::time::sleep(tokio::time::Duration::from_secs(2)).await;
                // Try SIGKILL if still alive
                let _ = kill(pid_nix, Signal::SIGKILL);
            }
            Err(_) => {
                n!("worker_proc_del_already_dead", "Process {} may already be dead", pid);
            }
        }
    }

    #[cfg(not(unix))]
    {
        return Err(anyhow::anyhow!("Process killing not supported on this platform"));
    }

    n!("worker_proc_del_ok", "✅ Worker process PID {} deleted successfully", pid);
    Ok(())
}
