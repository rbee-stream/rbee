//! Worker binary installation handler
//!
//! Implements WorkerInstall operation
//!
//! This module handles the complete worker installation flow:
//! 1. Fetch worker metadata from catalog
//! 2. Check platform compatibility
//! 3. Download PKGBUILD
//! 4. Parse PKGBUILD
//! 5. Tell the dependencies
//! 6. Execute build()
//! 7. Execute package()
//! 8. Install binary
//! 9. Add to the worker catalog
//! 10. Cleanup temp files

use anyhow::{Context, Result};
use crate::pkgbuild_executor::PkgBuildExecutor;
use crate::pkgbuild_parser::PkgBuild;
use rbee_contract::{Backend, ErrorCode, JobError};
use rbee_hive_worker_catalog::WorkerCatalog;
use rbee_jobs::JobCtx;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Worker metadata from catalog
///
/// The catalog (bin/80-global-worker-catalog) lists one entry per worker with a build
/// variant per backend; older entries had platforms/architectures at the top level.
#[derive(Debug, serde::Deserialize)]
struct WorkerMetadata {
    #[allow(dead_code)] // Deserialized but not used
    id: String,
    name: String,
    version: String,
    #[serde(default)]
    platforms: Vec<String>,
    #[serde(default)]
    architectures: Vec<String>,
    #[serde(default)]
    depends: Vec<String>,
    #[serde(default)]
    variants: Vec<WorkerVariant>,
    // Ignore other fields we don't need
}

/// One backend build of a worker (cpu, cuda, metal, rocm)
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkerVariant {
    backend: String,
    #[serde(default)]
    platforms: Vec<String>,
    #[serde(default)]
    architectures: Vec<String>,
    #[serde(default)]
    depends: Vec<String>,
    /// Catalog-relative PKGBUILD path for the prebuilt binary,
    /// e.g. "/pkgbuilds/release/llm-worker-rbee-cuda.PKGBUILD"
    pkgbuild_url: Option<String>,
    /// Catalog-relative PKGBUILD path that builds the worker from source
    pkgbuild_url_git: Option<String>,
    /// Name of the installed binary
    binary_name: Option<String>,
}

/// Split `llm-worker-rbee-cuda` into (`llm-worker-rbee`, Some(Cuda)).
fn split_backend(worker_id: &str) -> (&str, Option<Backend>) {
    match worker_id.rsplit_once('-') {
        Some((base, suffix)) if suffix.parse::<Backend>().is_ok() => (base, suffix.parse().ok()),
        _ => (worker_id, None),
    }
}

/// No release has a ROCm worker.
pub(crate) fn refuse_unsupported(backend: Backend) -> Result<()> {
    if backend == Backend::Rocm {
        let message = format!("Backend '{backend}' is not supported by this hive");
        return Err(JobError::new(ErrorCode::InvalidRequest, message).into());
    }
    Ok(())
}

/// Handle worker installation operation
///
/// Full implementation with PKGBUILD download and execution
///
/// `worker_id` is a catalog id, optionally with a backend suffix
/// (`llm-worker-rbee`, `llm-worker-rbee-cuda`). Without a suffix the CPU build is installed.
pub async fn handle_worker_install(worker_id: &str, worker_catalog: Arc<WorkerCatalog>, job: &JobCtx) -> Result<()> {
    let (catalog_id, backend) = split_backend(worker_id);
    install_worker(catalog_id, backend.unwrap_or(Backend::Cpu), worker_catalog, job).await
}

/// Install the `backend` build of catalog worker `worker_id` and register it in the
/// worker catalog.
pub async fn install_worker(
    worker_id: &str,
    backend: Backend,
    worker_catalog: Arc<WorkerCatalog>,
    job: &JobCtx,
) -> Result<()> {
    refuse_unsupported(backend)?;
    // 1. Fetch worker metadata from catalog
    job.progress("📦 Fetching worker metadata from catalog...");
    let worker = fetch_worker_metadata(worker_id).await?;

    // 1.5 Pick the build variant for the requested backend
    let variant = select_variant(&worker, backend)?;

    // 2. Check platform compatibility
    check_platform_compatibility(&worker, variant.as_ref())?;

    // 3. Download PKGBUILD: the prebuilt binary's, or the from-source one
    let from_source = build_from_source(variant.as_ref());
    job.progress(format!(
        "📄 Downloading PKGBUILD of {} v{} ({})...",
        worker.name,
        worker.version,
        if from_source { "build from source" } else { "prebuilt binary" }
    ));
    let pkgbuild_path = variant.as_ref().and_then(|v| {
        if from_source { v.pkgbuild_url_git.as_deref() } else { v.pkgbuild_url.as_deref() }
    });
    let pkgbuild_content = download_pkgbuild(worker_id, pkgbuild_path).await?;

    // 4. Parse PKGBUILD
    let pkgbuild = crate::pkgbuild_parser::PkgBuild::parse(&pkgbuild_content)?;

    // 5. Tell which programs the build needs
    let depends = match &variant {
        Some(v) if !v.depends.is_empty() => &v.depends,
        _ => &worker.depends,
    };
    if !depends.is_empty() {
        job.progress(format!("🔧 Needs: {}", depends.join(", ")));
    }

    // Preflight check - determine install directory before building
    let install_dir = determine_install_directory()?;

    // 6. Create temp directories
    let temp_dir = create_temp_directories(worker_id)?;
    let built = build(&pkgbuild, &temp_dir, job).await;
    if job.cancel.is_cancelled() {
        cleanup_temp_directories(&temp_dir).ok(); // Best effort cleanup
        anyhow::bail!("Installation cancelled");
    }
    built?;

    // 9. Install binary
    let binary_name = variant.as_ref().and_then(|v| v.binary_name.as_deref());
    let binary_path = install_binary(&temp_dir, &pkgbuild, binary_name, &install_dir)?;
    job.progress(format!("💾 Installed {}", binary_path.display()));

    // 10. Add to worker catalog
    add_to_catalog(&format!("{}-{}", worker_id, backend), backend, &pkgbuild, &binary_path, &worker_catalog)?;

    // 11. Cleanup
    cleanup_temp_directories(&temp_dir)
}

/// Fetch the sources, then run build() and package() of the PKGBUILD
async fn build(pkgbuild: &PkgBuild, temp_dir: &Path, job: &JobCtx) -> Result<()> {
    let srcdir = temp_dir.join("src");
    crate::source_fetcher::fetch_sources(&pkgbuild.source, &srcdir, job).await?;

    let executor = PkgBuildExecutor::new(srcdir, temp_dir.join("pkg"), temp_dir.to_path_buf());
    let mut output = LastLines::default();
    executor
        .build_with_cancellation(pkgbuild, job.cancel.clone(), |line| {
            output.add(line);
            job.progress(line);
        })
        .await
        .map_err(|error| output.add_to(error))?;
    anyhow::ensure!(!job.cancel.is_cancelled(), "Installation cancelled");

    let mut output = LastLines::default();
    executor
        .package(pkgbuild, |line| {
            output.add(line);
            job.progress(line);
        })
        .await
        .map_err(|error| output.add_to(error))
}

/// The end of a script's output, for its error: progress skips lines that come fast
#[derive(Default)]
struct LastLines(VecDeque<String>);

impl LastLines {
    const MAX: usize = 20;

    fn add(&mut self, line: &str) {
        if self.0.len() == Self::MAX {
            self.0.pop_front();
        }
        self.0.push_back(line.to_string());
    }

    fn add_to(&self, error: impl std::fmt::Display) -> anyhow::Error {
        anyhow::anyhow!("{error}. Last output:\n{}", Vec::from(self.0.clone()).join("\n"))
    }
}

/// Fetch worker metadata from catalog
async fn fetch_worker_metadata(worker_id: &str) -> Result<WorkerMetadata> {
    let catalog_url = env_config::worker_catalog_url();

    let url = format!("{}/workers/{}", catalog_url.trim_end_matches('/'), worker_id);
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .context("Failed to create HTTP client")?;
    let response = client
        .get(&url)
        .send()
        .await
        .context("Failed to fetch worker metadata")?;

    if response.status() == reqwest::StatusCode::NOT_FOUND {
        let message = format!("Worker '{worker_id}' not found in catalog");
        return Err(JobError::new(ErrorCode::NotFound, message).into());
    }
    let response = response.error_for_status().context("The worker catalog refused the request")?;
    let metadata: WorkerMetadata = response
        .json()
        .await
        .context("Failed to parse worker metadata")?;

    Ok(metadata)
}

/// Pick the variant for `backend`. `Ok(None)` for old catalog entries without variants.
fn select_variant(worker: &WorkerMetadata, backend: Backend) -> Result<Option<WorkerVariant>> {
    if worker.variants.is_empty() {
        return Ok(None);
    }
    worker
        .variants
        .iter()
        .find(|v| v.backend.eq_ignore_ascii_case(backend.as_str()))
        .cloned()
        .map(Some)
        .ok_or_else(|| {
            let available: Vec<&str> = worker.variants.iter().map(|v| v.backend.as_str()).collect();
            anyhow::anyhow!(
                "Worker '{}' has no '{}' build. Available: {}",
                worker.name,
                backend,
                available.join(", ")
            )
        })
}

/// Whether to build the worker from source instead of downloading the prebuilt binary:
/// when `RBEE_WORKER_BUILD=source` is set, or when the variant has no prebuilt binary.
fn build_from_source(variant: Option<&WorkerVariant>) -> bool {
    let Some(v) = variant else { return false };
    let wanted = std::env::var("RBEE_WORKER_BUILD").is_ok_and(|s| s.eq_ignore_ascii_case("source"));
    v.pkgbuild_url_git.is_some() && (wanted || v.pkgbuild_url.is_none())
}

/// Check platform compatibility
fn check_platform_compatibility(worker: &WorkerMetadata, variant: Option<&WorkerVariant>) -> Result<()> {
    let current_os = std::env::consts::OS;
    let current_arch = std::env::consts::ARCH;
    let (platforms, architectures) = match variant {
        Some(v) if !v.platforms.is_empty() => (&v.platforms, &v.architectures),
        _ => (&worker.platforms, &worker.architectures),
    };

    // Check OS ("macos" and "darwin" are the same platform)
    let os_matches = |p: &String| p == current_os || (current_os == "macos" && p == "darwin");
    if !platforms.iter().any(os_matches) {
        anyhow::bail!(
            "Platform incompatible. Worker requires: {:?}, Current platform: {}",
            platforms,
            current_os
        );
    }

    // Check architecture
    if !architectures.is_empty() && !architectures.iter().any(|a| a == current_arch) {
        anyhow::bail!(
            "Architecture incompatible. Worker requires: {:?}, Current architecture: {}",
            architectures,
            current_arch
        );
    }

    Ok(())
}

/// Download PKGBUILD from catalog: the variant's PKGBUILD if it names one, else
/// `/workers/{id}/PKGBUILD`.
async fn download_pkgbuild(worker_id: &str, variant_path: Option<&str>) -> Result<String> {
    let catalog_url = env_config::worker_catalog_url();

    let url = match variant_path {
        Some(path) => format!("{}/{}", catalog_url.trim_end_matches('/'), path.trim_start_matches('/')),
        None => format!("{}/workers/{}/PKGBUILD", catalog_url.trim_end_matches('/'), worker_id),
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .context("Failed to create HTTP client")?;
    let response = client
        .get(&url)
        .send()
        .await
        .context("Failed to download PKGBUILD")?;
    
    if !response.status().is_success() {
        anyhow::bail!(
            "PKGBUILD not found for worker '{}' (HTTP {})",
            worker_id,
            response.status()
        );
    }
    let content = response
        .text()
        .await
        .context("Failed to read PKGBUILD content")?;

    Ok(content)
}

/// Create temp directories for build
fn create_temp_directories(worker_id: &str) -> Result<PathBuf> {
    let temp_base = std::env::temp_dir().join("worker-install").join(worker_id);

    // Create directories
    std::fs::create_dir_all(&temp_base)?;
    std::fs::create_dir_all(temp_base.join("src"))?;
    std::fs::create_dir_all(temp_base.join("pkg"))?;

    Ok(temp_base)
}

/// Determine where to install the binary
/// 
/// Try /usr/local/bin first, fall back to ~/.local/bin
fn determine_install_directory() -> Result<PathBuf> {
    let system_dir = PathBuf::from("/usr/local/bin");
    
    // Check if we can write to /usr/local/bin
    if system_dir.exists() {
        // Try to create a test file
        let test_file = system_dir.join(".rbee-write-test");
        if std::fs::write(&test_file, b"test").is_ok() {
            let _ = std::fs::remove_file(&test_file);
            return Ok(system_dir);
        }
    }
    
    // Fall back to user-local directory
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .context("Could not determine home directory")?;
    
    let user_dir = PathBuf::from(home).join(".local").join("bin");
    
    // Create if it doesn't exist
    if !user_dir.exists() {
        std::fs::create_dir_all(&user_dir)
            .context(format!("Failed to create {}", user_dir.display()))?;
    }
    
    Ok(user_dir)
}

/// Install binary to determined directory
/// 
/// Install to user-provided directory (from preflight check)
fn install_binary(
    temp_dir: &PathBuf, 
    pkgbuild: &crate::pkgbuild_parser::PkgBuild,
    variant_binary: Option<&str>,
    install_dir: &PathBuf,
) -> Result<PathBuf> {
    let bin_dir = temp_dir.join("pkg").join("usr").join("local").join("bin");

    // The binary is named by the catalog variant, or after the package without its
    // -bin/-git suffix (llm-worker-rbee-bin installs llm-worker-rbee), or the package.
    let pkgname = pkgbuild.pkgname.as_str();
    let stripped = pkgname.strip_suffix("-bin").or_else(|| pkgname.strip_suffix("-git"));
    let candidates: Vec<&str> = variant_binary.into_iter().chain(stripped).chain([pkgname]).collect();
    let Some(binary_name) = candidates.iter().copied().find(|name| bin_dir.join(name).exists()) else {
        anyhow::bail!(
            "No binary named {} found in {}",
            candidates.join(" or "),
            bin_dir.display()
        );
    };
    let binary_src = bin_dir.join(binary_name);

    let binary_dest = install_dir.join(binary_name);

    // Copy binary
    std::fs::copy(&binary_src, &binary_dest).context(format!(
        "Failed to install binary to {}",
        binary_dest.display()
    ))?;

    // Set executable permissions (Unix only)
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&binary_dest)?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&binary_dest, perms)?;
    }

    Ok(binary_dest)
}

/// Add installed worker to catalog
/// 
/// Registers the installed binary in the worker catalog
/// so it shows up in the "Installed Workers" view
fn add_to_catalog(
    worker_id: &str, 
    backend: Backend,
    pkgbuild: &crate::pkgbuild_parser::PkgBuild, 
    binary_path: &PathBuf,
    catalog: &WorkerCatalog,
) -> Result<()> {
    use rbee_hive_worker_catalog::{WorkerBinary, Platform};
    use rbee_hive_artifact_catalog::catalog::ArtifactCatalog;
    
    // Get current platform
    let platform = Platform::current();
    
    // Get binary size
    let size = std::fs::metadata(binary_path)?.len();
    
    // Create unique ID: worker_id-version-platform
    let id = format!("{}-{}-{:?}", worker_id, pkgbuild.pkgver, platform).to_lowercase();
    
    // Create WorkerBinary entry
    let worker_binary = WorkerBinary::new(
        id.clone(),
        backend,
        platform,
        binary_path.clone(),
        size,
        pkgbuild.pkgver.clone(),
    );
    
    // Add to catalog
    catalog.add(worker_binary)?;
    
    Ok(())
}

/// Cleanup temp directories
fn cleanup_temp_directories(temp_dir: &PathBuf) -> Result<()> {
    if temp_dir.exists() {
        std::fs::remove_dir_all(temp_dir).context("Failed to cleanup temp directories")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_backend_suffix() {
        assert_eq!(split_backend("llm-worker-rbee-cuda"), ("llm-worker-rbee", Some(Backend::Cuda)));
        assert_eq!(split_backend("llm-worker-rbee"), ("llm-worker-rbee", None));
    }

    #[test]
    fn parses_current_catalog_entry_and_picks_variant() {
        let json = serde_json::json!({
            "id": "llm-worker-rbee",
            "name": "LLM Worker rbee",
            "version": "0.1.0",
            "variants": [
                {"backend": "cpu", "platforms": ["linux", "macos"], "architectures": ["x86_64", "aarch64"],
                 "depends": ["gcc"], "pkgbuildUrl": "/pkgbuilds/arch/llm-worker-rbee-bin.PKGBUILD",
                 "binaryName": "llm-worker-rbee"},
                {"backend": "cuda", "platforms": ["linux"], "architectures": ["x86_64"]}
            ]
        });
        let worker: WorkerMetadata = serde_json::from_value(json).unwrap();
        let cpu = select_variant(&worker, Backend::Cpu).unwrap().unwrap();
        assert_eq!(cpu.pkgbuild_url.as_deref(), Some("/pkgbuilds/arch/llm-worker-rbee-bin.PKGBUILD"));
        assert_eq!(cpu.binary_name.as_deref(), Some("llm-worker-rbee"));
        assert!(select_variant(&worker, Backend::Rocm).is_err());
    }

    #[test]
    fn parses_legacy_catalog_entry() {
        let json = serde_json::json!({
            "id": "llm-worker-rbee-cpu", "name": "x", "version": "0.1.0",
            "platforms": ["linux"], "architectures": ["x86_64"]
        });
        let worker: WorkerMetadata = serde_json::from_value(json).unwrap();
        assert!(select_variant(&worker, Backend::Cpu).unwrap().is_none());
    }

    /// The end of a job that runs `build_fn`, cancelled once `ready` holds
    async fn end_of_build(build_fn: &str, dir: &Path, ready: Option<&Path>) -> (Option<rbee_jobs::Cancel>, PathBuf) {
        let pkgbuild = PkgBuild::parse(&format!(
            "pkgname=x\npkgver=1\npkgrel=1\nbuild() {{\n{build_fn}\n}}\npackage() {{\ntouch \"$pkgdir/packaged\"\n}}\n"
        ));
        let (pkgbuild, temp_dir) = (pkgbuild.unwrap(), dir.to_path_buf());
        for sub in ["src", "pkg"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        let jobs = rbee_jobs::Jobs::default();
        let work = move |job: JobCtx| async move { build(&pkgbuild, &temp_dir, &job).await };
        let id = jobs.start(rbee_jobs::Policy::ToEnd, work).unwrap();
        match ready {
            Some(path) => while !path.exists() { tokio::time::sleep(std::time::Duration::from_millis(5)).await },
            None => tokio::time::sleep(std::time::Duration::from_secs(1)).await,
        }
        (jobs.cancel(&id).await, dir.join("pkg/packaged"))
    }

    #[tokio::test]
    async fn a_failed_build_tells_the_end_of_its_output() {
        let dir = tempfile::tempdir().unwrap();
        let script = "for i in $(seq 50); do echo line $i; done; echo 'no compiler found' >&2; exit 3";
        let (end, packaged) = end_of_build(script, dir.path(), None).await;

        let Some(rbee_jobs::Cancel::Ended(rbee_contract::JobEvent::Failed(error))) = end else { panic!("{end:?}") };
        assert!(error.message.contains("no compiler found"), "{}", error.message);
        assert!(error.message.contains("line 50") && !error.message.contains("line 10\n"), "{}", error.message);
        assert!(error.message.contains("exit code 3"), "{}", error.message);
        assert!(!packaged.exists());
    }

    #[tokio::test]
    async fn a_cancelled_build_has_stopped_with_its_child_processes() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("pid");
        let script = format!("sleep 1000 & echo $! > {0}.new; mv {0}.new {0}; wait", pid_file.display());
        let (end, packaged) = end_of_build(&script, dir.path(), Some(&pid_file)).await;

        assert_eq!(end, Some(rbee_jobs::Cancel::Ended(rbee_contract::JobEvent::Cancelled)));
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        let state = std::fs::read_to_string(format!("/proc/{}/stat", pid.trim())).unwrap_or_default();
        assert!(state.is_empty() || state.contains(") Z "), "still runs: {state}");
        assert!(!packaged.exists());
    }
}
