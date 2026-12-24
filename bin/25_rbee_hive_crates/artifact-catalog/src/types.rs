// Shared artifact types. What is stored in metadata.json must stay readable for 0.1.x hives.
use rbee_contract::Backend;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Status of a stored model or worker
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ArtifactStatus {
    /// Ready to use
    Available,

    /// Being downloaded
    Downloading,

    /// Download failed
    Failed {
        /// Error message
        error: String,
    },
}

/// Kind of model
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ModelType {
    /// Text generation
    Llm,
    /// Image generation
    Image,
    /// Audio generation
    Audio,
    /// Video generation
    Video,
}

/// Where a model came from
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ModelSource {
    /// HuggingFace model hub
    HuggingFace,
    /// CivitAI marketplace
    CivitAI,
    /// Local model
    Local,
    /// Other source
    Other(String),
}

/// Model in the catalog
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelEntry {
    /// Model id: "org/repo" or "org/repo:file.gguf"
    pub id: String,

    /// Human-readable name
    pub name: String,

    /// Author or organization
    #[serde(default)]
    pub author: Option<String>,

    /// Where it came from
    pub source: ModelSource,

    /// Path of the model file
    pub path: PathBuf,

    /// Size in bytes
    pub size: u64,

    /// Current status
    pub status: ArtifactStatus,

    /// When it was added to the catalog
    #[serde(default = "chrono::Utc::now")]
    pub added_at: chrono::DateTime<chrono::Utc>,

    /// Kind of model
    pub model_type: ModelType,

    /// Not used, but a 0.1.x hive can not read an entry without it
    pub config: serde_json::Value,
}

impl ModelEntry {
    /// A model that is ready to use
    pub fn new(id: String, name: String, path: PathBuf, size: u64) -> Self {
        Self {
            id,
            name,
            author: None,
            source: ModelSource::Local,
            path,
            size,
            status: ArtifactStatus::Available,
            added_at: chrono::Utc::now(),
            model_type: ModelType::Llm,
            config: serde_json::json!({}),
        }
    }
}

/// Operating system a worker runs on
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    /// Linux
    Linux,
    /// macOS
    MacOS,
    /// Windows
    Windows,
}

impl Platform {
    /// The platform this program runs on
    pub fn current() -> Self {
        if cfg!(target_os = "linux") {
            Platform::Linux
        } else if cfg!(target_os = "macos") {
            Platform::MacOS
        } else if cfg!(target_os = "windows") {
            Platform::Windows
        } else {
            panic!("Unsupported platform")
        }
    }
}

/// Installed worker program
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerBinary {
    /// Unique worker ID (e.g., "llm-worker-rbee-cpu-0.1.1-linux")
    pub id: String,

    /// What it computes on
    #[serde(rename = "workerType")]
    pub backend: Backend,

    /// Platform
    pub platform: Platform,

    /// Path of the program
    pub path: PathBuf,

    /// Size in bytes
    pub size: u64,

    /// Current status
    pub status: ArtifactStatus,

    /// Version
    pub version: String,

    /// When the worker was added
    #[serde(default = "chrono::Utc::now")]
    pub added_at: chrono::DateTime<chrono::Utc>,
}

impl WorkerBinary {
    /// A worker that is ready to use
    pub fn new(
        id: String,
        backend: Backend,
        platform: Platform,
        path: PathBuf,
        size: u64,
        version: String,
    ) -> Self {
        Self {
            id,
            backend,
            platform,
            path,
            size,
            status: ArtifactStatus::Available,
            version,
            added_at: chrono::Utc::now(),
        }
    }
}

/// Core artifact trait
///
/// Implemented by ModelEntry, WorkerBinary, etc.
pub trait Artifact: Clone + Serialize + for<'de> Deserialize<'de> {
    /// Unique identifier for this artifact
    fn id(&self) -> &str;

    /// Filesystem path to the artifact
    fn path(&self) -> &Path;

    /// Size in bytes
    fn size(&self) -> u64;

    /// Current status
    fn status(&self) -> &ArtifactStatus;

    /// Set status (mutable)
    fn set_status(&mut self, status: ArtifactStatus);

    /// Human-readable name
    fn name(&self) -> &str {
        self.id()
    }
}

/// Metadata for filesystem-based catalogs
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactMetadata<T> {
    /// The artifact itself
    pub artifact: T,

    /// When it was added to catalog
    pub added_at: chrono::DateTime<chrono::Utc>,

    /// Last accessed time (optional)
    pub last_accessed: Option<chrono::DateTime<chrono::Utc>>,
}

impl<T> ArtifactMetadata<T> {
    /// Create new metadata
    pub fn new(artifact: T) -> Self {
        Self { artifact, added_at: chrono::Utc::now(), last_accessed: None }
    }

    /// Update last accessed time
    pub fn touch(&mut self) {
        self.last_accessed = Some(chrono::Utc::now());
    }
}

// Implement Artifact trait for ModelEntry
impl Artifact for ModelEntry {
    fn id(&self) -> &str {
        &self.id
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn size(&self) -> u64 {
        self.size
    }

    fn status(&self) -> &ArtifactStatus {
        &self.status
    }

    fn set_status(&mut self, status: ArtifactStatus) {
        self.status = status;
    }

    fn name(&self) -> &str {
        &self.name
    }
}

// Implement Artifact trait for WorkerBinary
impl Artifact for WorkerBinary {
    fn id(&self) -> &str {
        &self.id
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn size(&self) -> u64 {
        self.size
    }

    fn status(&self) -> &ArtifactStatus {
        &self.status
    }

    fn set_status(&mut self, status: ArtifactStatus) {
        self.status = status;
    }

    fn name(&self) -> &str {
        &self.id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// metadata.json of a 0.1.1 hive; it reads what this version writes with the same required fields.
    #[test]
    fn stored_entries_keep_their_format() {
        let mut model = json!({
            "id": "org/repo:file.gguf", "name": "repo", "author": null, "source": "Local",
            "path": "/models/model.gguf", "size": 42, "status": "Available",
            "addedAt": "2026-12-24T20:16:49.227592296Z", "modelType": "Llm", "config": {}
        });
        let entry: ModelEntry = serde_json::from_value(model.clone()).unwrap();
        assert_eq!(serde_json::to_value(entry).unwrap(), model);
        model["status"] = json!({"Failed": {"error": "no space"}});
        let entry: ModelEntry = serde_json::from_value(model.clone()).unwrap();
        assert_eq!(serde_json::to_value(entry).unwrap(), model);

        let worker = json!({
            "id": "llm-worker-rbee-cuda-0.1.1-linux", "workerType": "cuda", "platform": "linux",
            "path": "/workers/llm-worker-rbee-cuda", "size": 42, "status": "Available", "version": "0.1.1",
            "addedAt": "2026-12-24T20:16:49.227592296Z"
        });
        let mut old = worker.clone();
        old["supportedArchitectures"] = json!([]);
        old["supportedFormats"] = json!([]);
        old["maxContextLength"] = json!(8192);
        old["supportsStreaming"] = json!(true);
        old["supportsBatching"] = json!(false);
        let entry: WorkerBinary = serde_json::from_value(old).unwrap();
        assert_eq!(serde_json::to_value(entry).unwrap(), worker);
    }
}
