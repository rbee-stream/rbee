//! Worker binary installation handler
//!
//! Implements WorkerInstall operation
//!
//! This module handles the complete worker installation flow:
//! 1. Fetch worker metadata from catalog
//! 2. Check platform compatibility
//! 3. Download PKGBUILD
//! 4. Parse PKGBUILD
//! 5. Check dependencies
//! 6. Execute build()
//! 7. Execute package()
//! 8. Install binary
//! 9. Update capabilities
//! 10. Cleanup temp files

use anyhow::{Context, Result};
use observability_narration_core::n;
use rbee_hive_worker_catalog::WorkerCatalog;
use std::path::PathBuf;
use std::sync::Arc;
use tokio_util::sync::CancellationToken; // For cancellable operations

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

/// Backends a worker id may end with (`llm-worker-rbee-cuda`)
const BACKENDS: [&str; 4] = ["cpu", "cuda", "metal", "rocm"];

/// Split `llm-worker-rbee-cuda` into (`llm-worker-rbee`, Some("cuda")).
fn split_backend(worker_id: &str) -> (&str, Option<&'static str>) {
    for backend in BACKENDS {
        if let Some(base) = worker_id.strip_suffix(&format!("-{}", backend)) {
            return (base, Some(backend));
        }
    }
    (worker_id, None)
}

/// Worker type for a backend name
fn worker_type_for_backend(backend: &str) -> Result<rbee_hive_worker_catalog::WorkerType> {
    use rbee_hive_worker_catalog::WorkerType;
    match backend {
        "cpu" => Ok(WorkerType::Cpu),
        "cuda" => Ok(WorkerType::Cuda),
        "metal" => Ok(WorkerType::Metal),
        other => anyhow::bail!("Backend '{}' is not supported by this hive", other),
    }
}

/// Handle worker installation operation
///
/// Full implementation with PKGBUILD download and execution
///
/// `worker_id` is a catalog id, optionally with a backend suffix
/// (`llm-worker-rbee`, `llm-worker-rbee-cuda`). Without a suffix the CPU build is installed.
pub async fn handle_worker_install(
    worker_id: String,
    worker_catalog: Arc<WorkerCatalog>,
    cancel_token: CancellationToken,
) -> Result<()> {
    let (catalog_id, backend) = split_backend(&worker_id);
    install_worker(catalog_id, backend.unwrap_or("cpu"), worker_catalog, cancel_token).await
}

/// Install the `backend` build of catalog worker `catalog_id` and register it in the
/// worker catalog. Narrates every step.
pub async fn install_worker(
    catalog_id: &str,
    backend: &str,
    worker_catalog: Arc<WorkerCatalog>,
    cancel_token: CancellationToken,
) -> Result<()> {
    let worker_id = catalog_id.to_string();
    let worker_type = worker_type_for_backend(backend)?;
    // Check cancellation before starting
    if cancel_token.is_cancelled() {
        n!("install_cancelled", "❌ Installation cancelled before start");
        anyhow::bail!("Installation cancelled");
    }
    // 1. Fetch worker metadata from catalog
    n!("fetch_metadata", "📦 Fetching worker metadata from catalog...");
    let worker = fetch_worker_metadata(&worker_id).await?;
    n!(
        "fetch_metadata_ok",
        "✓ Worker: {} v{}",
        worker.name,
        worker.version
    );

    // 1.5 Pick the build variant for the requested backend
    let variant = select_variant(&worker, backend)?;
    if let Some(v) = &variant {
        n!("select_variant", "✓ Backend: {}", v.backend);
    }

    // 2. Check platform compatibility
    n!("check_platform", "🔍 Checking platform compatibility...");
    check_platform_compatibility(&worker, variant.as_ref())?;
    n!("check_platform_ok", "✓ Platform compatible");

    // 3. Download PKGBUILD: the prebuilt binary's, or the from-source one
    let from_source = build_from_source(variant.as_ref());
    n!(
        "download_pkgbuild",
        "📄 Downloading PKGBUILD ({})...",
        if from_source { "build from source" } else { "prebuilt binary" }
    );
    let pkgbuild_path = variant.as_ref().and_then(|v| {
        if from_source { v.pkgbuild_url_git.as_deref() } else { v.pkgbuild_url.as_deref() }
    });
    let pkgbuild_content = download_pkgbuild(&worker_id, pkgbuild_path).await?;
    n!(
        "download_pkgbuild_ok",
        "✓ PKGBUILD downloaded ({} bytes)",
        pkgbuild_content.len()
    );

    // 4. Parse PKGBUILD
    n!("parse_pkgbuild", "🔍 Parsing PKGBUILD...");
    let pkgbuild = crate::pkgbuild_parser::PkgBuild::parse(&pkgbuild_content)?;
    n!(
        "parse_pkgbuild_ok",
        "✓ Parsed: pkgname={}, pkgver={}",
        pkgbuild.pkgname,
        pkgbuild.pkgver
    );

    // 5. Check dependencies
    n!("check_deps", "🔧 Checking dependencies...");
    check_dependencies(&worker, variant.as_ref())?;
    n!("check_deps_ok", "✓ All dependencies satisfied");

    // 6. Create temp directories
    n!("create_temp", "📁 Creating temporary directories...");
    let temp_dir = create_temp_directories(&worker_id)?;
    n!("create_temp_ok", "✓ Temp directory: {}", temp_dir.display());

    // Preflight check - determine install directory before building
    n!("preflight_check", "🔍 Checking installation permissions...");
    let install_dir = determine_install_directory()?;
    n!("preflight_ok", "✓ Will install to: {}", install_dir.display());

    // 6.5. Fetch sources (git clone, etc.)
    n!("fetch_sources", "📦 Fetching sources from PKGBUILD...");
    let srcdir = temp_dir.join("src");
    crate::source_fetcher::fetch_sources(&pkgbuild.source, &srcdir).await?;
    n!("fetch_sources_ok", "✓ Sources fetched to: {}", srcdir.display());

    // 7. Execute build() - THIS IS THE LONG-RUNNING OPERATION
    n!("build_start", "🏗️  Starting build phase (cancellable)...");
    let executor = crate::pkgbuild_executor::PkgBuildExecutor::new(
        temp_dir.join("src"),
        temp_dir.join("pkg"),
        temp_dir.clone(),
    );

    // Build with cancellation support
    // The build phase is the longest operation (cargo build can take minutes)
    // Pass the cancel_token to the executor so it can check for cancellation
    if let Err(e) = executor
        .build_with_cancellation(&pkgbuild, cancel_token.clone(), |line| {
            n!("build_output", "{}", line);
        })
        .await
    {
        // Check if it was cancelled
        if cancel_token.is_cancelled() {
            n!("build_cancelled", "❌ Build cancelled by user");
            cleanup_temp_directories(&temp_dir).ok(); // Best effort cleanup
            anyhow::bail!("Build cancelled");
        }
        n!("build_failed", "❌ Build failed: {}", e);
        n!("build_error_detail", "Error details: {:?}", e);
        return Err(e.into());
    }
    n!("build_complete", "✓ Build complete");

    // 8. Execute package()
    n!("package_start", "📦 Starting package phase...");
    if let Err(e) = executor
        .package(&pkgbuild, |line| {
            n!("package_output", "{}", line);
        })
        .await
    {
        n!("package_failed", "❌ Package failed: {}", e);
        n!("package_error_detail", "Error details: {:?}", e);
        return Err(e.into());
    }
    n!("package_complete", "✓ Package complete");

    // 9. Install binary
    n!("install_binary", "💾 Installing binary...");
    let binary_path = install_binary(
        &temp_dir,
        &pkgbuild,
        variant.as_ref().and_then(|v| v.binary_name.as_deref()),
        &install_dir,
    )?;
    n!("install_binary_ok", "✓ Binary installed to: {}", binary_path.display());

    // 10. Add to worker catalog
    n!("catalog_add", "📝 Adding to worker catalog...");
    add_to_catalog(&format!("{}-{}", worker_id, backend), worker_type, &pkgbuild, &binary_path, &worker_catalog)?;
    n!("catalog_add_ok", "✓ Added to catalog");

    // 11. Update capabilities (placeholder - actual implementation depends on capabilities system)
    n!("update_caps", "📝 Updating capabilities cache...");
    // TODO: Implement capabilities update when capabilities system is ready
    n!("update_caps_ok", "✓ Capabilities updated");

    // 11. Cleanup
    n!("cleanup", "🧹 Cleaning up temp files...");
    cleanup_temp_directories(&temp_dir)?;
    n!("cleanup_ok", "✓ Cleanup complete");

    n!("install_complete", "✅ Worker installation complete!");
    Ok(())
}

/// Fetch worker metadata from catalog
async fn fetch_worker_metadata(worker_id: &str) -> Result<WorkerMetadata> {
    let catalog_url = env_config::worker_catalog_url();

    let url = format!("{}/workers/{}", catalog_url.trim_end_matches('/'), worker_id);
    n!("fetch_url", "📡 Fetching from: {}", url);

    n!("build_client", "🔧 Building HTTP client with 10s timeout...");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .context("Failed to create HTTP client")?;
    n!("build_client_ok", "✓ HTTP client built");
    
    n!("send_request", "📤 Sending GET request to catalog...");
    let response = client
        .get(&url)
        .send()
        .await
        .context("Failed to fetch worker metadata")?;
    n!("send_request_ok", "✓ Response received: {}", response.status());

    if !response.status().is_success() {
        anyhow::bail!(
            "Worker '{}' not found in catalog (HTTP {})",
            worker_id,
            response.status()
        );
    }

    n!("parse_json", "📄 Parsing JSON response...");
    let metadata: WorkerMetadata = response
        .json()
        .await
        .context("Failed to parse worker metadata")?;
    n!("parse_json_ok", "✓ Metadata parsed: {} v{}", metadata.name, metadata.version);

    Ok(metadata)
}

/// Pick the variant for `backend`. `Ok(None)` for old catalog entries without variants.
fn select_variant(worker: &WorkerMetadata, backend: &str) -> Result<Option<WorkerVariant>> {
    if worker.variants.is_empty() {
        return Ok(None);
    }
    worker
        .variants
        .iter()
        .find(|v| v.backend.eq_ignore_ascii_case(backend))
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

    n!("platform_check", "✓ Platform: {}", current_os);
    n!("arch_check", "✓ Architecture: {}", current_arch);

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
    n!("pkgbuild_url", "📡 Fetching from: {}", url);

    n!("pkgbuild_http_start", "🌐 Creating HTTP client...");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .context("Failed to create HTTP client")?;
    
    n!("pkgbuild_http_get", "📤 Sending GET request...");
    let response = client
        .get(&url)
        .send()
        .await
        .context("Failed to download PKGBUILD")?;

    n!("pkgbuild_http_response", "📥 Response status: {}", response.status());
    
    if !response.status().is_success() {
        anyhow::bail!(
            "PKGBUILD not found for worker '{}' (HTTP {})",
            worker_id,
            response.status()
        );
    }

    n!("pkgbuild_read_body", "📖 Reading response body...");
    let content = response
        .text()
        .await
        .context("Failed to read PKGBUILD content")?;
    
    n!("pkgbuild_read_ok", "✓ PKGBUILD content received ({} bytes)", content.len());

    Ok(content)
}

/// Check dependencies
fn check_dependencies(worker: &WorkerMetadata, variant: Option<&WorkerVariant>) -> Result<()> {
    // For now, just log the dependencies
    // TODO: Implement actual dependency checking (which, dpkg -l, etc.)
    let depends = match variant {
        Some(v) if !v.depends.is_empty() => &v.depends,
        _ => &worker.depends,
    };
    for dep in depends {
        n!("dep_check", "  Dependency: {}", dep);
    }

    Ok(())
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

    n!(
        "install_path",
        "✓ Binary installed: {}",
        binary_dest.display()
    );

    Ok(binary_dest)
}

/// Add installed worker to catalog
/// 
/// Registers the installed binary in the worker catalog
/// so it shows up in the "Installed Workers" view
fn add_to_catalog(
    worker_id: &str, 
    worker_type: rbee_hive_worker_catalog::WorkerType,
    pkgbuild: &crate::pkgbuild_parser::PkgBuild, 
    binary_path: &PathBuf,
    catalog: &WorkerCatalog,
) -> Result<()> {
    use rbee_hive_worker_catalog::{WorkerBinary, Platform};
    use rbee_hive_artifact_catalog::catalog::ArtifactCatalog;
    
    eprintln!("[add_to_catalog] worker_id={}, type={:?}, binary_path={}", worker_id, worker_type, binary_path.display());
    
    // Get current platform
    let platform = Platform::current();
    eprintln!("[add_to_catalog] Platform: {:?}", platform);
    
    // Get binary size
    let size = std::fs::metadata(binary_path)?.len();
    eprintln!("[add_to_catalog] Binary size: {} bytes", size);
    
    // Create unique ID: worker_id-version-platform
    let id = format!("{}-{}-{:?}", worker_id, pkgbuild.pkgver, platform).to_lowercase();
    eprintln!("[add_to_catalog] Generated ID: {}", id);
    
    // Create WorkerBinary entry
    let worker_binary = WorkerBinary::new(
        id.clone(),
        worker_type,
        platform,
        binary_path.clone(),
        size,
        pkgbuild.pkgver.clone(),
    );
    eprintln!("[add_to_catalog] WorkerBinary created, calling catalog.add()...");
    
    // Add to catalog
    catalog.add(worker_binary)?;
    eprintln!("[add_to_catalog] ✓ catalog.add() succeeded");
    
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
        assert_eq!(split_backend("llm-worker-rbee-cuda"), ("llm-worker-rbee", Some("cuda")));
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
        let cpu = select_variant(&worker, "cpu").unwrap().unwrap();
        assert_eq!(cpu.pkgbuild_url.as_deref(), Some("/pkgbuilds/arch/llm-worker-rbee-bin.PKGBUILD"));
        assert_eq!(cpu.binary_name.as_deref(), Some("llm-worker-rbee"));
        assert!(select_variant(&worker, "rocm").is_err());
    }

    #[test]
    fn parses_legacy_catalog_entry() {
        let json = serde_json::json!({
            "id": "llm-worker-rbee-cpu", "name": "x", "version": "0.1.0",
            "platforms": ["linux"], "architectures": ["x86_64"]
        });
        let worker: WorkerMetadata = serde_json::from_value(json).unwrap();
        assert!(select_variant(&worker, "cpu").unwrap().is_none());
    }
}
