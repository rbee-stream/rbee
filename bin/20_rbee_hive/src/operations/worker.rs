//! Worker operations: the catalog of workers, the installed workers and the running worker processes

use anyhow::{Context, Result};
use rbee_contract::{
    Backend, CatalogWorker, CatalogWorkers, ErrorCode, InstalledWorker, InstalledWorkers, JobError, WorkerProcess,
    WorkerProcesses, WorkerSpawned,
};
use rbee_daemon::{check_bind, local_url, Settings, Source, HIVE};
use rbee_hive_artifact_catalog::ArtifactCatalog; // Needed for trait methods
use rbee_hive_model_catalog::ModelCatalog;
use rbee_hive_monitor::{MonitorConfig, ProcessMonitor};
use rbee_hive_worker_catalog::{Platform, WorkerBinary, WorkerCatalog};
use rbee_jobs::JobCtx;
use serde_json::Value;
use std::collections::BTreeSet;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::process::Child;
use tokio::time::timeout;

/// The settings of the hive that are for its workers
pub(crate) struct WorkerSettings {
    /// Address that they listen on
    pub(crate) bind: IpAddr,
    /// The secret that they ask for: that of the hive
    pub(crate) token: Option<String>,
    /// Address of the worker catalog, without a slash at the end
    pub(crate) catalog_url: String,
    /// Build a worker from source also when the catalog has the program
    pub(crate) from_source: bool,
    /// The hive's PATH, where a worker program can be too
    pub(crate) path: String,
}

impl WorkerSettings {
    pub(crate) fn read(source: &Source, hive: &Settings) -> Result<Self> {
        let bind = source.parse("RBEE_WORKER_BIND_ADDR")?.unwrap_or(hive.bind);
        check_bind(&HIVE, source, "RBEE_WORKER_BIND_ADDR", bind, hive.token.is_some())?;
        let catalog_url = source.get("WORKER_CATALOG_URL").unwrap_or("https://gwc.rbee.stream");
        Ok(Self {
            bind,
            token: hive.token.clone(),
            catalog_url: catalog_url.trim_end_matches('/').to_string(),
            from_source: source.get("RBEE_WORKER_BUILD").is_some_and(|build| build.eq_ignore_ascii_case("source")),
            path: source.get("PATH").unwrap_or_default().to_string(),
        })
    }

    /// What a worker finds in its environment
    fn env(&self) -> Vec<(String, String)> {
        let mut env = vec![("RBEE_WORKER_BIND_ADDR".to_string(), self.bind.to_string())];
        env.extend(self.token.clone().map(|token| ("RBEE_TOKEN".to_string(), token)));
        env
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

/// Start a worker that serves `model`, installing the worker first when this machine has none
pub(crate) async fn spawn(
    model: &str,
    backend: Option<Backend>,
    device: Option<u32>,
    settings: &WorkerSettings,
    worker_catalog: Arc<WorkerCatalog>,
    model_catalog: &ModelCatalog,
    port_assigner: &port_assigner::PortAssigner,
    job: &JobCtx,
) -> Result<WorkerSpawned> {
    let (backend, device) = crate::devices::choose(backend, device, crate::devices::detect).await?;

    // The worker loads the model file the hive downloaded
    let model = super::model::find(model, model_catalog)?;
    job.progress(format!("🚀 Starting a {backend} worker with model '{}' on device {device}", model.id));

    // Install the worker binary first if this machine has none for this backend
    let binary_path = ensure_worker_binary(backend, settings, worker_catalog, job).await?.path;
    anyhow::ensure!(!job.cancel.is_cancelled(), "Cancelled before the worker started");

    // Allocate port dynamically using PortAssigner
    let port = port_assigner.assign()
        .ok_or_else(|| anyhow::anyhow!("No ports available (all 8080-9999 in use)"))?;

    let worker_id = format!("worker-{}-{}", backend, port);
    let args = worker_args(&binary_path, &worker_id, &model.path, &model.id, backend, device, port);

    let health_url = format!("{}/health", local_url(settings.bind, port));

    job.progress(format!("⏳ Waiting for worker '{worker_id}' to load the model"));
    let config = MonitorConfig { group: "llm".into(), instance: port.to_string(), cpu_limit: None, memory_limit: None, env: settings.env() };
    let program = binary_path.to_str().context("Binary path contains invalid UTF-8")?;
    let worker = ProcessMonitor::spawn_monitored(config, program, args).await?;
    wait_until_ready(worker, &health_url, job).await.with_context(|| format!("Worker '{worker_id}' did not start"))?;
    Ok(WorkerSpawned { worker_id })
}

/// Reading a large model from a slow disk takes minutes; a worker opens its port only after that
const LOAD_LIMIT: Duration = Duration::from_secs(30 * 60);

/// Wait until the started worker answers. One that does not, or whose start is cancelled, has ended when this returns.
async fn wait_until_ready(mut worker: Child, health_url: &str, job: &JobCtx) -> Result<()> {
    let ready = tokio::select! {
        ready = timeout(LOAD_LIMIT, health_poll::poll_health(health_url, usize::MAX, 500, 1.0)) => {
            ready.unwrap_or_else(|_| Err(anyhow::anyhow!("It did not answer within {} minutes", LOAD_LIMIT.as_secs() / 60)))
        }
        ended = worker.wait() => Err(anyhow::anyhow!("It stopped while it loaded the model ({})", ended?)),
        _ = job.cancel.cancelled() => Err(anyhow::anyhow!("Cancelled")),
    };
    if ready.is_err() {
        // At once: it has no work to finish. Fails only when it has already ended.
        let _ = worker.kill().await;
    }
    ready
}

/// Catalog id of the LLM worker in the global worker catalog
const LLM_WORKER_CATALOG_ID: &str = "llm-worker-rbee";

/// Find the worker binary for `backend`, installing it if missing: first a binary
/// already on this machine (e.g. built with cargo), else the worker catalog's build.
async fn ensure_worker_binary(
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

    if let Some(path) = find_local_worker_binary(backend, &settings.path) {
        job.progress(format!("✓ Found {} on this machine", path.display()));
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let id = format!("{}-{}-local-{:?}", LLM_WORKER_CATALOG_ID, backend, Platform::current()).to_lowercase();
        let binary = WorkerBinary::new(id, backend, Platform::current(), path, size, "local".to_string());
        worker_catalog.add(binary.clone())?;
        return Ok(binary);
    }

    crate::worker_install::install_worker(LLM_WORKER_CATALOG_ID, backend, settings, worker_catalog.clone(), job)
        .await
        .with_context(|| format!("Could not install the {backend} worker"))?;

    worker_catalog
        .find_by_backend_and_platform(backend, Platform::current())
        .ok_or_else(|| anyhow::anyhow!("Worker install finished but no {} worker is in the catalog", backend))
}

/// Look for an already-built LLM worker binary for `backend`: `llm-worker-rbee-<backend>`
/// (or `llm-worker-rbee` for cpu) in ~/.local/bin, /usr/local/bin, PATH, and the cargo
/// target directory next to this hive binary.
fn find_local_worker_binary(backend: Backend, path: &str) -> Option<PathBuf> {
    let mut names = vec![format!("{}-{}", LLM_WORKER_CATALOG_ID, backend)];
    if backend == Backend::Cpu {
        names.push(LLM_WORKER_CATALOG_ID.to_string());
    }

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

// ============================================================================
// WORKER PROCESS OPERATIONS
// ============================================================================

/// The worker that a line of `ps -o pid=,args=` shows, if it is one a hive started
fn worker_process(line: &str) -> Option<WorkerProcess> {
    let (pid, args) = line.trim_start().split_once(' ')?;
    let (program, _) = args.split_once(" --")?;
    let value = |flag: &str| args.split_once(flag).and_then(|(_, rest)| rest.split_whitespace().next());
    let id = value(" --worker-id ").filter(|_| program.contains("worker-rbee"))?;
    let model = value(" --model-ref ").unwrap_or_default();
    Some(WorkerProcess {
        id: id.to_string(),
        pid: pid.parse().ok()?,
        model: model.strip_prefix("hf:").unwrap_or(model).to_string(),
    })
}

/// List the running worker processes
pub(crate) async fn process_list() -> Result<WorkerProcesses> {
    let output = tokio::process::Command::new("ps")
        .args(["-A", "-ww", "-o", "pid=,args="])
        .output()
        .await
        .context("Failed to run ps")?;
    anyhow::ensure!(output.status.success(), "ps failed: {}", String::from_utf8_lossy(&output.stderr).trim());
    let lines = String::from_utf8_lossy(&output.stdout);
    Ok(WorkerProcesses { workers: lines.lines().filter_map(worker_process).collect() })
}

/// Show one worker process
pub(crate) async fn process_get(pid: u32) -> Result<WorkerProcess> {
    let running = process_list().await?.workers.into_iter().find(|worker| worker.pid == pid);
    running.ok_or_else(|| not_found(format!("No worker process has PID {pid}")))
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
#[cfg(unix)]
pub(crate) async fn process_delete(pid: u32) -> Result<()> {
    use nix::sys::signal::{kill, Signal};
    use nix::unistd::Pid;

    // Only signal a single, real worker process. pid 0 and negative pids
    // (u32 values above i32::MAX) would signal whole process groups.
    let refused = |reason: &str| JobError::new(ErrorCode::InvalidRequest, format!("Refusing to kill PID {pid}: {reason}"));
    let raw = i32::try_from(pid).ok().filter(|p| *p > 1).ok_or_else(|| refused("not a valid worker PID"))?;
    if !is_worker_process(raw).await {
        return Err(refused("not an rbee worker process").into());
    }

    let pid = Pid::from_raw(raw);
    // It may have ended by itself since the check
    if kill(pid, Signal::SIGTERM).is_ok() {
        tokio::time::sleep(tokio::time::Duration::from_secs(2)).await;
        let _ = kill(pid, Signal::SIGKILL);
    }
    Ok(())
}

/// Stop a worker process
#[cfg(not(unix))]
pub(crate) async fn process_delete(_pid: u32) -> Result<()> {
    anyhow::bail!("Process killing not supported on this platform")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbee_contract::JobEvent;
    use rbee_jobs::{Cancel, Jobs, Policy};
    use std::path::Path;

    #[test]
    fn worker_args_match_each_binary() {
        let model = Path::new("/models/q.gguf");
        let cpu = worker_args(Path::new("/bin/llm-worker-rbee-cpu"), "w", model, "Qwen/X", Backend::Cpu, 0, 8080);
        assert!(cpu.windows(2).any(|w| w == ["--model-ref", "hf:Qwen/X"]));
        assert!(cpu.windows(2).any(|w| w == ["--model", "/models/q.gguf"]));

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

    #[test]
    fn a_catalog_worker_has_the_platforms_of_its_variants() {
        let worker = catalog_worker(&serde_json::json!({
            "id": "w", "name": "W", "description": "d",
            "variants": [{"platforms": ["linux", "macos"]}, {"platforms": ["linux"]}]
        }));
        assert_eq!(worker.platforms, "linux, macos");
    }

    /// How the job ends that waits for the process `args`, and that process. `cancel` cancels the job at once.
    async fn start_of(args: &[&str], health_url: String, cancel: bool) -> (JobEvent, u32) {
        let worker = tokio::process::Command::new(args[0]).args(&args[1..]).spawn().unwrap();
        let pid = worker.id().unwrap();
        let jobs = Jobs::default();
        let work = |job: JobCtx| async move { wait_until_ready(worker, &health_url, &job).await };
        let id = jobs.start(Policy::ToEnd, work).unwrap();
        if cancel {
            let Some(Cancel::Ended(end)) = jobs.cancel(&id).await else { panic!("not ended") };
            return (end, pid);
        }
        let routes = rbee_jobs::routes(jobs, |_: Value| unreachable!());
        let url = format!("{}/v1/jobs/{id}/stream", serve(routes).await);
        let events = reqwest::get(url).await.unwrap().text().await.unwrap();
        let end = events.lines().rfind(|line| line.starts_with("data: ")).unwrap();
        (serde_json::from_str(&end["data: ".len()..]).unwrap(), pid)
    }

    async fn serve(routes: axum::Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        url
    }

    fn runs(pid: u32) -> bool {
        nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid as i32), None).is_ok()
    }

    /// Nothing listens there
    const SILENT: &str = "http://127.0.0.1:1/health";

    #[tokio::test]
    async fn a_cancelled_start_leaves_no_worker() {
        // It does not listen to a SIGTERM either
        let args = ["sh", "-c", "trap '' TERM; while :; do sleep 0.1; done"];
        let (end, pid) = start_of(&args, SILENT.into(), true).await;
        assert_eq!(end, JobEvent::Cancelled);
        assert!(!runs(pid));
    }

    #[tokio::test(start_paused = true)]
    async fn a_worker_that_never_answers_is_stopped() {
        let (end, pid) = start_of(&["sleep", "1000"], SILENT.into(), false).await;
        let JobEvent::Failed(error) = end else { panic!("{end:?}") };
        assert_eq!(error.message, "It did not answer within 30 minutes");
        assert!(!runs(pid));
    }

    #[tokio::test]
    async fn a_worker_that_ends_while_it_starts_fails_at_once() {
        let (end, _) = start_of(&["sh", "-c", "exit 3"], SILENT.into(), false).await;
        let JobEvent::Failed(error) = end else { panic!("{end:?}") };
        assert_eq!(error.message, "It stopped while it loaded the model (exit status: 3)");
    }

    #[tokio::test]
    async fn a_worker_that_answers_goes_on() {
        let health = axum::Router::new().route("/health", axum::routing::get(|| async { "ok" }));
        let health_url = format!("{}/health", serve(health).await);
        let (end, pid) = start_of(&["sleep", "1000"], health_url, false).await;
        assert_eq!(end, JobEvent::Done);
        assert!(runs(pid));
        nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid as i32), nix::sys::signal::SIGKILL).unwrap();
    }

    #[test]
    fn only_workers_of_a_hive_are_worker_processes() {
        let args = worker_args(
            Path::new("/home/a b/bin/llm-worker-rbee-cuda"),
            "worker-cuda-8080",
            Path::new("/models/q.gguf"),
            "Qwen/X:q.gguf",
            Backend::Cuda,
            0,
            8080,
        );
        let line = format!("  4321 /home/a b/bin/llm-worker-rbee-cuda {}", args.join(" "));
        let worker = WorkerProcess { id: "worker-cuda-8080".into(), pid: 4321, model: "Qwen/X:q.gguf".into() };
        assert_eq!(worker_process(&line), Some(worker));

        for other in [
            "  4322 grep --color=auto worker-rbee --worker-id w",
            "  4323 /usr/bin/llm-worker-rbee-cpu --help",
            "  4324 vim llm-worker-rbee.rs",
            "",
        ] {
            assert_eq!(worker_process(other), None, "{other}");
        }
    }
}
