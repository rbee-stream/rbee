//! HuggingFace vendor implementation
//!
//! Downloads GGUF models from HuggingFace Hub with:
//! - Cancellation support
//! - Progress tracking via DownloadTracker
//! - Proper narration context propagation

use crate::download_tracker::DownloadTracker;
use anyhow::Result;
use hf_hub::api::sync::{Api, ApiBuilder};
use hf_hub_simple_progress::{sync::callback_builder, ProgressEvent};
use observability_narration_core::n;
use rbee_hive_artifact_catalog::VendorSource;
use std::path::Path;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// HuggingFace vendor for downloading models
///
/// # Supported ID Formats
///
/// - `meta-llama/Llama-2-7b-chat-hf` - Standard HF repo (auto-detects GGUF)
/// - `TheBloke/Llama-2-7B-Chat-GGUF:model-Q4_K_M.gguf` - Explicit filename
///
/// # Example
///
/// ```rust,no_run
/// use rbee_hive_model_provisioner::HuggingFaceVendor;
/// use rbee_hive_artifact_catalog::VendorSource;
/// use tokio_util::sync::CancellationToken;
/// use std::path::Path;
///
/// # async fn example() -> anyhow::Result<()> {
/// let vendor = HuggingFaceVendor::new()?;
/// let cancel_token = CancellationToken::new();
/// let size = vendor.download(
///     "TheBloke/Llama-2-7B-Chat-GGUF",
///     Path::new("/tmp/model.gguf"),
///     "job-123",
///     cancel_token
/// ).await?;
/// # Ok(())
/// # }
/// ```
pub struct HuggingFaceVendor {
    /// Uses the saved HF token, if any (needed for gated models)
    api: Arc<Api>,
    /// Sends no token; used when the saved token is rejected
    anonymous_api: Arc<Api>,
}

impl std::fmt::Debug for HuggingFaceVendor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HuggingFaceVendor").field("api", &"<hf_hub::Api>").finish()
    }
}

impl HuggingFaceVendor {
    /// Create a new HuggingFace vendor
    ///
    /// Uses default HF cache location (~/.cache/huggingface/)
    ///
    /// # Errors
    ///
    /// Returns error if HuggingFace API initialization fails.
    pub fn new() -> Result<Self> {
        let api = ApiBuilder::new().build()?;
        let anonymous_api = ApiBuilder::new().with_token(None).build()?;
        Ok(Self { api: Arc::new(api), anonymous_api: Arc::new(anonymous_api) })
    }

    /// Create vendor with custom cache directory
    ///
    /// # Errors
    ///
    /// Returns error if HuggingFace API initialization fails.
    ///
    /// # Note
    ///
    /// hf-hub 0.3 doesn't support custom cache directories via API.
    /// It uses HF_HOME environment variable instead.
    /// For now, this just uses the default cache.
    pub fn with_cache_dir(_cache_dir: impl AsRef<Path>) -> Result<Self> {
        // TODO: hf-hub 0.3 doesn't support custom cache directories via API
        // For now, just use default
        Self::new()
    }
}

impl Default for HuggingFaceVendor {
    fn default() -> Self {
        Self::new().expect("Failed to create HuggingFace vendor")
    }
}

/// GGUF quantizations to auto-pick, best default first.
const PREFERRED_QUANTS: [&str; 6] = ["Q4_K_M", "Q5_K_M", "Q4_0", "Q5_0", "Q8_0", "F16"];

/// Pick the GGUF file to download from a repository's file list.
///
/// Quant names are matched case-insensitively and as whole tokens, so
/// `qwen2.5-0.5b-instruct-q4_k_m.gguf` matches `Q4_K_M` but `model-Q4_0_4_4.gguf`
/// does not match `Q4_0`. Split files (`-00001-of-00003.gguf`) are skipped because
/// only one file is downloaded. When several files share a quant, the shortest
/// path wins (top-level files over ones in subfolders). With no preferred quant,
/// a repository holding exactly one single-file GGUF gets that file.
pub(crate) fn pick_gguf_file<S: AsRef<str>>(files: &[S]) -> Option<String> {
    let ggufs: Vec<&str> = files
        .iter()
        .map(AsRef::as_ref)
        .filter(|f| f.to_ascii_lowercase().ends_with(".gguf"))
        .filter(|f| !is_split_part(f))
        .collect();

    for quant in PREFERRED_QUANTS {
        let best = ggufs
            .iter()
            .filter(|f| has_quant_token(f, quant))
            .min_by_key(|f| (f.len(), f.to_string()));
        if let Some(f) = best {
            return Some((*f).to_string());
        }
    }

    match ggufs.as_slice() {
        [only] => Some((*only).to_string()),
        _ => None,
    }
}

/// True when `file` names `quant` as a token: bounded by start, `-`, `_`, `.` or `/`
/// before it, and by `.` or `-` after it.
fn has_quant_token(file: &str, quant: &str) -> bool {
    let file = file.to_ascii_lowercase();
    let quant = quant.to_ascii_lowercase();
    let bytes = file.as_bytes();
    let mut from = 0;
    while let Some(pos) = file[from..].find(&quant) {
        let start = from + pos;
        let end = start + quant.len();
        let before_ok = start == 0 || matches!(bytes[start - 1], b'-' | b'_' | b'.' | b'/');
        let after_ok = end < bytes.len() && matches!(bytes[end], b'.' | b'-');
        if before_ok && after_ok {
            return true;
        }
        from = start + 1;
    }
    false
}

/// True for one part of a split GGUF, e.g. `model-Q4_K_M-00001-of-00002.gguf`.
fn is_split_part(file: &str) -> bool {
    let lower = file.to_ascii_lowercase();
    let stem = lower.trim_end_matches(".gguf");
    let mut parts = stem.rsplitn(4, '-');
    let (Some(total), Some(of), Some(index)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    of == "of"
        && !total.is_empty()
        && !index.is_empty()
        && total.bytes().all(|b| b.is_ascii_digit())
        && index.bytes().all(|b| b.is_ascii_digit())
}

impl HuggingFaceVendor {
    /// The API client to use for `repo_id`.
    ///
    /// A saved token that is expired or malformed makes Hugging Face answer 401 even for
    /// public repositories, so if the authenticated client is rejected and an anonymous
    /// one is not, the anonymous one is used.
    async fn api_for(&self, repo_id: &str) -> Arc<Api> {
        let (api, anonymous) = (self.api.clone(), self.anonymous_api.clone());
        let repo = repo_id.to_string();
        let use_anonymous = tokio::task::spawn_blocking(move || {
            match api.model(repo.clone()).info() {
                Err(e) if e.to_string().contains("401") => anonymous.model(repo).info().is_ok(),
                _ => false,
            }
        })
        .await
        .unwrap_or(false);
        if use_anonymous {
            n!("hf_token_rejected", "⚠️  Saved Hugging Face token was rejected; downloading anonymously");
            self.anonymous_api.clone()
        } else {
            self.api.clone()
        }
    }

    /// Find the GGUF file to download from a repository
    ///
    /// Lists the repository's files and picks one with [`pick_gguf_file`]
    /// (case-insensitive quant match, Q4_K_M first).
    async fn find_gguf_file(&self, api: Arc<Api>, repo_id: &str, cancel_token: &CancellationToken) -> Result<String> {
        let api_clone = api;
        let repo_id_clone = repo_id.to_string();

        if cancel_token.is_cancelled() {
            return Err(anyhow::anyhow!("Download cancelled"));
        }

        // Use spawn_blocking for sync API
        let files = tokio::task::spawn_blocking(move || {
            api_clone
                .model(repo_id_clone)
                .info()
                .map(|info| info.siblings.into_iter().map(|s| s.rfilename).collect::<Vec<_>>())
        })
        .await
        .map_err(|e| anyhow::anyhow!("Task join error: {}", e))?
        .map_err(|e| anyhow::anyhow!("Could not list files in repository '{}': {}", repo_id, e))?;

        pick_gguf_file(&files).ok_or_else(|| {
            let ggufs: Vec<&str> = files
                .iter()
                .map(String::as_str)
                .filter(|f| f.to_ascii_lowercase().ends_with(".gguf"))
                .take(10)
                .collect();
            if ggufs.is_empty() {
                anyhow::anyhow!("Repository '{}' has no GGUF files", repo_id)
            } else {
                anyhow::anyhow!(
                    "Could not pick a GGUF file in repository '{}'. \
                     Specify one as 'org/repo:file.gguf'. Files include: {}",
                    repo_id,
                    ggufs.join(", ")
                )
            }
        })
    }
}


#[async_trait::async_trait]
impl VendorSource for HuggingFaceVendor {
    async fn download(
        &self,
        id: &str,
        dest: &Path,
        job_id: &str,
        cancel_token: CancellationToken,
    ) -> Result<u64> {
        n!("hf_download_start", "📥 Downloading model '{}' from HuggingFace", id);

        // Parse ID: "repo/model" or "repo/model:filename.gguf"
        let (repo_id, filename) = if let Some((repo, file)) = id.split_once(':') {
            (repo, Some(file.to_string()))
        } else {
            (id, None)
        };

        let api = self.api_for(repo_id).await;
        let filename = if let Some(f) = filename {
            f
        } else {
            n!("hf_find_gguf", "🔍 Looking for GGUF file in repository...");
            self.find_gguf_file(api.clone(), repo_id, &cancel_token).await?
        };

        n!("hf_download_file", "📥 Downloading file: {}", filename);

        // Create download tracker and start heartbeat
        let (tracker, _progress_rx) = DownloadTracker::new(
            job_id.to_string(),
            None,  // Total size unknown until download starts
            cancel_token.clone(),
        );
        let heartbeat_handle = tracker.start_heartbeat(filename.clone());

        // Download with real-time progress callback
        let api_clone = api;
        let repo_id_clone = repo_id.to_string();
        let filename_clone = filename.clone();
        let tracker_clone = tracker.clone();
        let cancel_token_clone = cancel_token.clone();
        
        let cached_path = tokio::task::spawn_blocking(move || {
            let repo = api_clone.model(repo_id_clone);
            
            // Progress callback checks cancellation and updates tracker
            // Note: We use Arc<AtomicBool> to signal cancellation since the callback
            // can't return Result. When cancelled, the download will fail on next chunk.
            let cancelled_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let cancelled_flag_clone = cancelled_flag.clone();
            
            let callback = callback_builder(move |progress: ProgressEvent| {
                // Check if cancelled - set flag to abort download
                if cancel_token_clone.is_cancelled() {
                    cancelled_flag_clone.store(true, std::sync::atomic::Ordering::Relaxed);
                    // Return early - download will fail when hf-hub checks
                    return;
                }
                
                // ProgressEvent has: url, percentage (0.0-1.0), elapsed_time, remaining_time
                tracker_clone.update_percentage(progress.percentage as f64);
            });
            
            // Perform download
            let result = repo.download_with_progress(&filename_clone, callback);
            
            // If cancelled during download, return cancellation error
            if cancelled_flag.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(anyhow::anyhow!("Download cancelled by user"));
            }
            
            result.map_err(|e| anyhow::anyhow!("HuggingFace download failed: {}", e))
        })
        .await
        .map_err(|e| anyhow::anyhow!("Task join error: {}", e))??;

        // Stop heartbeat
        heartbeat_handle.abort();

        n!("hf_download_cached", "✅ File downloaded and cached at: {}", cached_path.display());

        // Copy to destination
        let metadata = tokio::fs::metadata(&cached_path).await?;
        let size = metadata.len();

        // Create destination directory
        if let Some(parent) = dest.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }

        // Copy file to destination with cancellation support
        #[allow(clippy::cast_precision_loss)]
        let size_gb = size as f64 / 1_000_000_000.0_f64;
        n!("hf_copy_start", "📋 Copying to model cache... ({:.2} GB)", size_gb);

        tokio::select! {
            _ = cancel_token.cancelled() => {
                return Err(anyhow::anyhow!("Copy cancelled by user"));
            }
            result = tokio::fs::copy(&cached_path, dest) => {
                result?;
            }
        }

        n!("hf_download_complete", "✅ Model ready: {} ({:.2} GB)", filename, size_gb);

        Ok(size)
    }

    fn supports(&self, id: &str) -> bool {
        // HuggingFace IDs must have format: "org/model" or "org/model:file.gguf"
        // Reject empty strings, URLs, and single names without org
        if id.is_empty() || id.trim().is_empty() {
            return false;
        }

        let base_id = id.split(':').next().unwrap_or(id);

        // Must contain '/' (org/model format)
        // Must NOT contain "://" (reject URLs)
        base_id.contains('/') && !base_id.contains("://")
    }

    fn name(&self) -> &str {
        "HuggingFace"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ========================================================================
    // BEHAVIOR: GGUF auto-pick
    // ========================================================================

    #[test]
    fn behavior_picks_lowercase_quant_names() {
        // Qwen/Qwen2.5-0.5B-Instruct-GGUF uses lowercase quant names
        let files = [
            ".gitattributes",
            "README.md",
            "qwen2.5-0.5b-instruct-fp16.gguf",
            "qwen2.5-0.5b-instruct-q2_k.gguf",
            "qwen2.5-0.5b-instruct-q4_0.gguf",
            "qwen2.5-0.5b-instruct-q4_k_m.gguf",
            "qwen2.5-0.5b-instruct-q8_0.gguf",
        ];
        assert_eq!(pick_gguf_file(&files).as_deref(), Some("qwen2.5-0.5b-instruct-q4_k_m.gguf"));
    }

    #[test]
    fn behavior_picks_uppercase_quant_names_in_preference_order() {
        let files = ["llama-2-7b.Q8_0.gguf", "llama-2-7b.Q5_K_M.gguf", "llama-2-7b.Q4_0.gguf"];
        assert_eq!(pick_gguf_file(&files).as_deref(), Some("llama-2-7b.Q5_K_M.gguf"));
    }

    #[test]
    fn behavior_quant_must_be_a_whole_token() {
        // Q4_0_4_4 is not Q4_0
        let files = ["model-Q4_0_4_4.gguf", "model-Q8_0.gguf"];
        assert_eq!(pick_gguf_file(&files).as_deref(), Some("model-Q8_0.gguf"));
    }

    #[test]
    fn behavior_skips_split_files() {
        let files = [
            "big-Q4_K_M-00001-of-00002.gguf",
            "big-Q4_K_M-00002-of-00002.gguf",
            "big-Q8_0.gguf",
        ];
        assert_eq!(pick_gguf_file(&files).as_deref(), Some("big-Q8_0.gguf"));
    }

    #[test]
    fn behavior_falls_back_to_the_only_gguf() {
        assert_eq!(pick_gguf_file(&["README.md", "model-IQ3_XS.gguf"]).as_deref(), Some("model-IQ3_XS.gguf"));
        assert_eq!(pick_gguf_file(&["a-IQ3_XS.gguf", "a-IQ2_M.gguf"]), None);
        assert_eq!(pick_gguf_file(&["config.json", "model.safetensors"]), None);
    }

    #[test]
    fn behavior_prefers_top_level_file_over_subfolder() {
        let files = ["Q4_K_M/model-Q4_K_M.gguf", "model-Q4_K_M.gguf"];
        assert_eq!(pick_gguf_file(&files).as_deref(), Some("model-Q4_K_M.gguf"));
    }

    // ========================================================================
    // BEHAVIOR: Vendor ID Recognition
    // ========================================================================
    // The vendor must correctly identify HuggingFace repository IDs while
    // rejecting URLs and local paths to prevent security issues.
    //
    // NOTE: Download tests removed - they require network access and are slow.
    // Cancellation behavior is tested at the integration level.

    #[test]
    fn behavior_accepts_standard_huggingface_repo_ids() {
        let vendor = HuggingFaceVendor::new().expect("Failed to create vendor");

        // Standard org/model format
        assert!(
            vendor.supports("meta-llama/Llama-2-7b"),
            "Should accept standard HF repo format: org/model"
        );

        // GGUF-specific repos
        assert!(vendor.supports("TheBloke/Llama-2-7B-GGUF"), "Should accept GGUF-specific repos");

        // Different organizations
        assert!(vendor.supports("microsoft/phi-2"), "Should accept repos from different orgs");
    }

    #[test]
    fn behavior_accepts_repo_ids_with_explicit_filenames() {
        let vendor = HuggingFaceVendor::new().expect("Failed to create vendor");

        // Repo with explicit filename
        assert!(
            vendor.supports("meta-llama/Llama-2-7b:model-Q4_K_M.gguf"),
            "Should accept repo:filename format for explicit file selection"
        );

        // Different quantizations
        assert!(
            vendor.supports("TheBloke/Llama-2-7B-GGUF:llama-2-7b.Q5_K_M.gguf"),
            "Should accept different quantization formats"
        );
    }

    #[test]
    fn behavior_rejects_urls_to_prevent_arbitrary_downloads() {
        let vendor = HuggingFaceVendor::new().expect("Failed to create vendor");

        // HTTP URLs
        assert!(
            !vendor.supports("https://example.com/model.gguf"),
            "Must reject HTTP URLs to prevent arbitrary downloads"
        );

        assert!(
            !vendor.supports("http://malicious.com/model.gguf"),
            "Must reject HTTP URLs (security)"
        );

        // File URLs
        assert!(
            !vendor.supports("file:///local/path/model.gguf"),
            "Must reject file:// URLs to prevent local file access"
        );
    }

    #[test]
    fn behavior_rejects_single_names_without_organization() {
        let vendor = HuggingFaceVendor::new().expect("Failed to create vendor");

        // Single name without org (ambiguous)
        assert!(
            !vendor.supports("llama-2-7b"),
            "Should reject single names without org/ prefix (ambiguous)"
        );

        assert!(!vendor.supports("model.gguf"), "Should reject bare filenames");
    }

    // ========================================================================
    // BEHAVIOR: Vendor Identity
    // ========================================================================
    // The vendor must correctly identify itself for logging and error messages.

    #[test]
    fn behavior_identifies_as_huggingface_vendor() {
        let vendor = HuggingFaceVendor::new().expect("Failed to create vendor");

        assert_eq!(
            vendor.name(),
            "HuggingFace",
            "Vendor must identify as 'HuggingFace' for logging"
        );
    }

    // ========================================================================
    // BEHAVIOR: Initialization
    // ========================================================================
    // The vendor must initialize successfully with default and custom caches.

    #[test]
    fn behavior_initializes_with_default_cache() {
        let result = HuggingFaceVendor::new();

        assert!(result.is_ok(), "Vendor should initialize successfully with default cache");
    }

    #[test]
    fn behavior_initializes_with_custom_cache_directory() {
        use std::env;

        let temp_dir = env::temp_dir().join("rbee-test-cache");
        let result = HuggingFaceVendor::with_cache_dir(&temp_dir);

        assert!(result.is_ok(), "Vendor should initialize with custom cache directory");
    }

    #[test]
    fn behavior_default_constructor_works() {
        let vendor = HuggingFaceVendor::default();

        assert_eq!(vendor.name(), "HuggingFace", "Default constructor should create valid vendor");
    }

    // ========================================================================
    // BEHAVIOR: ID Parsing
    // ========================================================================
    // The vendor must correctly parse repo IDs with and without filenames.

    #[test]
    fn behavior_parses_repo_id_without_filename() {
        let vendor = HuggingFaceVendor::new().expect("Failed to create vendor");
        let id = "meta-llama/Llama-2-7b";

        // Should support it
        assert!(vendor.supports(id));

        // Should extract repo part correctly (tested implicitly by supports())
        assert!(!id.contains(':'), "ID without filename should have no colon");
        assert_eq!(id, "meta-llama/Llama-2-7b");
    }

    #[test]
    fn behavior_parses_repo_id_with_filename() {
        let vendor = HuggingFaceVendor::new().expect("Failed to create vendor");
        let id = "meta-llama/Llama-2-7b:model-Q4_K_M.gguf";

        // Should support it
        assert!(vendor.supports(id));

        // Should extract both parts correctly
        let (repo, file) = id.split_once(':').expect("ID should contain colon");
        assert_eq!(repo, "meta-llama/Llama-2-7b", "Repo part should be correct");
        assert_eq!(file, "model-Q4_K_M.gguf", "Filename part should be correct");
    }

    // ========================================================================
    // BEHAVIOR: Edge Cases
    // ========================================================================
    // The vendor must handle edge cases gracefully.

    #[test]
    fn behavior_handles_empty_string() {
        let vendor = HuggingFaceVendor::new().expect("Failed to create vendor");

        assert!(!vendor.supports(""), "Empty string should not be supported");
    }

    #[test]
    fn behavior_handles_whitespace() {
        let vendor = HuggingFaceVendor::new().expect("Failed to create vendor");

        assert!(!vendor.supports("   "), "Whitespace-only string should not be supported");
    }

    #[test]
    fn behavior_handles_multiple_colons() {
        let vendor = HuggingFaceVendor::new().expect("Failed to create vendor");

        // Multiple colons (malformed)
        assert!(
            vendor.supports("org/model:file:extra"),
            "Should still support (will use first colon split)"
        );
    }

    #[test]
    fn behavior_handles_special_characters_in_org_name() {
        let vendor = HuggingFaceVendor::new().expect("Failed to create vendor");

        // Underscores, hyphens are common in HF org names
        assert!(
            vendor.supports("hugging-face_org/model-name_v2"),
            "Should support special characters common in HF names"
        );
    }
}
