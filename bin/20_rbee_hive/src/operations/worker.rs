//! Worker catalog and process operations
//!
//!
//! Handles:
//! - WorkerCatalogList: List available workers from Hono catalog
//! - WorkerCatalogGet: Get worker details from Hono catalog
//! - WorkerInstalledGet: Get installed worker details
//! - WorkerInstall: Install worker from catalog
//! - WorkerRemove: Remove installed worker
//! - WorkerListInstalled: List installed workers
//! - WorkerSpawn: Start a worker process
//! - WorkerProcessList/Get/Delete: Manage running worker processes

use anyhow::Result;
use observability_narration_core::n;
use operations_contract::Operation;
use rbee_hive_artifact_catalog::{Artifact, ArtifactCatalog}; // Needed for trait methods
use rbee_hive_model_catalog::ModelCatalog;
use rbee_hive_worker_catalog::{Platform, WorkerBinary, WorkerCatalog, WorkerType};
use std::path::PathBuf;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// Handle worker-related operations
///
pub async fn handle_worker_operation(
    operation: &Operation,
    worker_catalog: Arc<WorkerCatalog>,
    model_catalog: Arc<ModelCatalog>,
    port_assigner: &port_assigner::PortAssigner,
    job_id: &str,
    get_cancel_token: impl FnOnce() -> Option<CancellationToken>,
) -> Result<()> {
    match operation {
        Operation::WorkerCatalogList(request) => {
            handle_worker_catalog_list(request).await
        }
        Operation::WorkerCatalogGet(request) => {
            handle_worker_catalog_get(request).await
        }
        Operation::WorkerInstalledGet(request) => {
            handle_worker_installed_get(request, worker_catalog).await
        }
        Operation::WorkerInstall(request) => {
            handle_worker_install(request, worker_catalog, job_id, get_cancel_token).await
        }
        Operation::WorkerRemove(request) => {
            handle_worker_remove(request, worker_catalog).await
        }
        Operation::WorkerListInstalled(request) => {
            handle_worker_list_installed(request, worker_catalog).await
        }
        Operation::WorkerSpawn(request) => {
            let cancel_token = get_cancel_token().unwrap_or_default();
            handle_worker_spawn(request, worker_catalog, model_catalog, port_assigner, job_id, cancel_token).await
        }
        Operation::WorkerProcessList(request) => {
            handle_worker_process_list(request).await
        }
        Operation::WorkerProcessGet(request) => {
            handle_worker_process_get(request).await
        }
        Operation::WorkerProcessDelete(request) => {
            handle_worker_process_delete(request).await
        }
        _ => Err(anyhow::anyhow!("Not a worker operation")),
    }
}

// ============================================================================
// WORKER CATALOG OPERATIONS
// ============================================================================

async fn handle_worker_catalog_list(request: &operations_contract::WorkerCatalogListRequest) -> Result<()> {
    let hive_id = &request.hive_id;
    n!("worker_catalog_list_start", "📋 Listing available workers from catalog (hive '{}')", hive_id);
    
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
                    let simplified: Vec<serde_json::Value> = workers.iter().map(|w| {
                        serde_json::json!({
                            "id": w["id"],
                            "name": w["name"],
                            "type": w["worker_type"],
                            "platforms": w["platforms"]
                                .as_array()
                                .map(|arr| arr.iter()
                                    .filter_map(|v| v.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", "))
                                .unwrap_or_else(|| "unknown".to_string()),
                            "description": w["description"]
                        })
                    }).collect();
                    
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

async fn handle_worker_catalog_get(request: &operations_contract::WorkerCatalogGetRequest) -> Result<()> {
    let hive_id = &request.hive_id;
    let worker_id = &request.worker_id;
    n!("worker_catalog_get_start", "🔍 Getting worker '{}' from catalog (hive '{}')", worker_id, hive_id);
    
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

async fn handle_worker_installed_get(
    request: &operations_contract::WorkerCatalogGetRequest,
    worker_catalog: Arc<WorkerCatalog>,
) -> Result<()> {
    let hive_id = &request.hive_id;
    let worker_id = &request.worker_id;
    n!("worker_installed_get_start", "🔍 Getting installed worker '{}' (hive '{}')", worker_id, hive_id);
    
    // Find worker in catalog
    let workers = worker_catalog.list();
    let worker = workers.iter().find(|w| w.id() == worker_id)
        .ok_or_else(|| anyhow::anyhow!("Worker '{}' not found in catalog", worker_id))?;
    
    let response = serde_json::json!({
        "id": worker.id(),
        "name": worker.name(),
        "worker_type": format!("{:?}", worker.worker_type),
        "platform": format!("{:?}", worker.platform),
        "version": worker.version,
        "size": worker.size(),
        "path": worker.path().display().to_string(),
        "added_at": worker.added_at.to_rfc3339(),
    });
    
    n!("worker_installed_get_ok", "✅ Found installed worker '{}'", worker_id);
    n!("worker_installed_get_json", "{}", response.to_string());
    Ok(())
}

async fn handle_worker_install(
    request: &operations_contract::WorkerInstallRequest,
    worker_catalog: Arc<WorkerCatalog>,
    _job_id: &str,
    get_cancel_token: impl FnOnce() -> Option<CancellationToken>,
) -> Result<()> {
    n!(
        "worker_install_start",
        "📦 Installing worker '{}' on hive '{}'",
        request.worker_id,
        request.hive_id
    );

    // Get cancellation token from job registry
    let cancel_token = get_cancel_token()
        .ok_or_else(|| anyhow::anyhow!("Job not found in registry"))?;

    crate::worker_install::handle_worker_install(
        request.worker_id.clone(),
        worker_catalog,
        cancel_token,
    )
    .await?;

    n!(
        "worker_install_complete",
        "✅ Worker '{}' installation complete",
        request.worker_id
    );
    Ok(())
}

async fn handle_worker_remove(
    request: &operations_contract::WorkerRemoveRequest,
    worker_catalog: Arc<WorkerCatalog>,
) -> Result<()> {
    let hive_id = &request.hive_id;
    let worker_id = &request.worker_id;
    n!("worker_remove_start", "🗑️  Removing worker '{}' from hive '{}'", worker_id, hive_id);
    
    // Check if worker exists before attempting removal
    if !worker_catalog.contains(worker_id) {
        n!("worker_remove_not_found", "❌ Worker '{}' not found in catalog", worker_id);
        return Err(anyhow::anyhow!("Worker '{}' not found in catalog", worker_id));
    }
    
    // Remove from catalog
    worker_catalog.remove(worker_id)?;
    
    n!("worker_remove_ok", "✅ Worker '{}' removed from catalog", worker_id);
    Ok(())
}

async fn handle_worker_list_installed(
    request: &operations_contract::WorkerListInstalledRequest,
    worker_catalog: Arc<WorkerCatalog>,
) -> Result<()> {
    let hive_id = &request.hive_id;
    n!("worker_list_installed_start", "📋 Listing installed workers on hive '{}'", hive_id);
    
    // List all installed workers from catalog
    let workers = worker_catalog.list();
    
    n!("worker_list_installed_count", "Found {} installed workers", workers.len());
    
    // Convert to JSON response for frontend
    let response = serde_json::json!({
        "workers": workers.iter().map(|w| {
            serde_json::json!({
                "id": w.id(),
                "name": w.name(),
                "worker_type": format!("{:?}", w.worker_type),
                "platform": format!("{:?}", w.platform),
                "version": w.version,
                "size": w.size(),
                "path": w.path().display().to_string(),
                "added_at": w.added_at.to_rfc3339(),
            })
        }).collect::<Vec<_>>()
    });
    
    n!("worker_list_installed_ok", "✅ Listed {} installed workers", workers.len());
    n!("worker_list_installed_json", "{}", response.to_string());
    Ok(())
}

async fn handle_worker_spawn(
    request: &operations_contract::WorkerSpawnRequest,
    worker_catalog: Arc<WorkerCatalog>,
    model_catalog: Arc<ModelCatalog>,
    port_assigner: &port_assigner::PortAssigner,
    job_id: &str,
    cancel_token: CancellationToken,
) -> Result<()> {
    use lifecycle_local::{start_daemon, HttpDaemonConfig, StartConfig};

    n!(
        "worker_spawn_start",
        "🚀 Spawning worker '{}' with model '{}' on device {}",
        request.worker,
        request.model,
        request.device
    );

    // Determine worker type from worker string
    let worker_type = match request.worker.as_str() {
        "cuda" => WorkerType::Cuda,
        "cpu" => WorkerType::Cpu,
        "metal" => WorkerType::Metal,
        _ => return Err(anyhow::anyhow!("Unsupported worker type: {}", request.worker)),
    };

    // The worker loads the model file the hive downloaded
    let model_path = model_catalog
        .get(&request.model)
        .map(|m| m.path().to_path_buf())
        .map_err(|_| {
            anyhow::anyhow!(
                "Model '{}' is not downloaded on this machine. Download it first (model_download).",
                request.model
            )
        })?;

    // Install the worker binary first if this machine has none for this backend
    let worker_binary = ensure_worker_binary(worker_type, &request.worker, worker_catalog, cancel_token).await?;
    let binary_path = worker_binary.path().to_path_buf();
    n!("worker_spawn_binary", "🔧 Using worker binary {}", binary_path.display());

    // Allocate port dynamically using PortAssigner
    let port = port_assigner.assign()
        .ok_or_else(|| anyhow::anyhow!("No ports available (all 8080-9999 in use)"))?;
    
    n!("worker_spawn_port", "📍 Assigned port {} to worker", port);
    
    let worker_id = format!("worker-{}-{}", request.worker, port);
    let args = worker_args(&binary_path, &worker_id, &model_path, &request.model, &request.worker, request.device, port);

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
    Ok(())
}

/// Catalog id of the LLM worker in the global worker catalog
const LLM_WORKER_CATALOG_ID: &str = "llm-worker-rbee";

/// Find the worker binary for `worker_type`, installing it if missing: first a binary
/// already on this machine (e.g. built with cargo), else the worker catalog's build.
async fn ensure_worker_binary(
    worker_type: WorkerType,
    backend: &str,
    worker_catalog: Arc<WorkerCatalog>,
    cancel_token: CancellationToken,
) -> Result<WorkerBinary> {
    if let Some(binary) = worker_catalog
        .find_by_type_and_platform(worker_type, Platform::current())
        .filter(|b| b.path().exists())
    {
        return Ok(binary);
    }

    n!("worker_spawn_install", "📦 No {} worker installed on this machine yet. Installing it first...", backend);

    if let Some(path) = find_local_worker_binary(backend) {
        n!("worker_spawn_found_local", "✓ Found {} on this machine", path.display());
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let id = format!("{}-{}-local-{:?}", LLM_WORKER_CATALOG_ID, backend, Platform::current()).to_lowercase();
        let binary = WorkerBinary::new(id, worker_type, Platform::current(), path, size, "local".to_string());
        worker_catalog.add(binary.clone())?;
        n!("worker_spawn_install_ok", "✅ {} worker registered", backend);
        return Ok(binary);
    }

    crate::worker_install::install_worker(LLM_WORKER_CATALOG_ID, backend, worker_catalog.clone(), cancel_token)
        .await
        .map_err(|e| anyhow::anyhow!("Could not install the {} worker: {}", backend, e))?;

    worker_catalog
        .find_by_type_and_platform(worker_type, Platform::current())
        .ok_or_else(|| anyhow::anyhow!("Worker install finished but no {} worker is in the catalog", backend))
}

/// Look for an already-built LLM worker binary for `backend`: `llm-worker-rbee-<backend>`
/// (or `llm-worker-rbee` for cpu) in ~/.local/bin, /usr/local/bin, PATH, and the cargo
/// target directory next to this hive binary.
fn find_local_worker_binary(backend: &str) -> Option<PathBuf> {
    let mut names = vec![format!("{}-{}", LLM_WORKER_CATALOG_ID, backend)];
    if backend == "cpu" {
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
    backend: &str,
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
        let cpu = worker_args(Path::new("/bin/llm-worker-rbee-cpu"), "w", model, "Qwen/X", "cpu", 0, 8080);
        assert!(cpu.windows(2).any(|w| w == ["--model-ref", "hf:Qwen/X"]));
        assert!(cpu.windows(2).any(|w| w == ["--model", "/models/q.gguf"]));
        assert!(!cpu.contains(&"--queen-url".to_string()));
        assert!(cpu.contains(&"--hive-url".to_string()));

        let cuda = worker_args(Path::new("/bin/llm-worker-rbee-cuda"), "w", model, "Qwen/X", "cuda", 1, 8080);
        assert!(cuda.windows(2).any(|w| w == ["--cuda-device", "1"]));
        assert!(cuda.windows(2).any(|w| w == ["--model-ref", "hf:Qwen/X"]));

        let rocm = worker_args(Path::new("/bin/llm-worker-rbee-rocm"), "w", model, "Qwen/X", "rocm", 2, 8080);
        assert!(rocm.windows(2).any(|w| w == ["--rocm-device", "2"]));
        assert!(!rocm.contains(&"--backend".to_string()));

        let generic = worker_args(Path::new("/bin/llm-worker-rbee"), "w", model, "Qwen/X", "cpu", 0, 8080);
        assert!(generic.windows(2).any(|w| w == ["--backend", "cpu"]));
        assert!(generic.windows(2).any(|w| w == ["--device", "0"]));
    }
}

// ============================================================================
// WORKER PROCESS OPERATIONS
// ============================================================================

async fn handle_worker_process_list(request: &operations_contract::WorkerProcessListRequest) -> Result<()> {
    let hive_id = &request.hive_id;
    n!("worker_proc_list_start", "📋 Listing worker processes on hive '{}'", hive_id);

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

async fn handle_worker_process_get(request: &operations_contract::WorkerProcessGetRequest) -> Result<()> {
    let hive_id = &request.hive_id;
    let pid = request.pid;

    n!(
        "worker_proc_get_start",
        "🔍 Getting worker process PID {} on hive '{}'",
        pid,
        hive_id
    );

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

async fn handle_worker_process_delete(request: &operations_contract::WorkerProcessDeleteRequest) -> Result<()> {
    let hive_id = &request.hive_id;
    let pid = request.pid;

    n!(
        "worker_proc_del_start",
        "🗑️  Deleting worker process PID {} on hive '{}'",
        pid,
        hive_id
    );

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
