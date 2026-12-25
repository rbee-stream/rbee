// Shared artifact catalog abstraction
#![warn(missing_docs)]
#![warn(clippy::all)]

//! rbee-hive-artifact-catalog
//!
//! The catalog that model-catalog uses.

/// Catalog implementations
pub mod catalog;
/// Core types and traits
pub mod types;

// Re-export main types
pub use catalog::{ArtifactCatalog, FilesystemCatalog};
pub use types::{Artifact, ArtifactStatus, ModelEntry, ModelSource, ModelType};
