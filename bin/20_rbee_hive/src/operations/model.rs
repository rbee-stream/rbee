//! Model operations: download, list, get and delete

use anyhow::Result;
use rbee_contract::{resolve, ErrorCode, JobError, ModelId, ModelInfo, ModelList, ModelState, NoSingleModel};
use rbee_hive_artifact_catalog::{ArtifactCatalog, ArtifactProvisioner, ArtifactStatus};
use rbee_hive_model_catalog::{ModelCatalog, ModelEntry};
use rbee_hive_model_provisioner::ModelProvisioner;
use rbee_jobs::JobCtx;

fn info(model: &ModelEntry) -> ModelInfo {
    ModelInfo {
        id: model.id.clone(),
        name: model.name.clone(),
        size: model.size,
        state: ModelState::Ready,
        percent: None,
        job_id: None,
    }
}

/// The id of the stored model that `query` means, if there is one
fn stored_id(query: &str, catalog: &ModelCatalog) -> Result<Option<String>> {
    let models = catalog.list();
    match resolve(query, models.iter().map(|m| m.id.as_str())) {
        Ok(id) => Ok(Some(id.to_string())),
        Err(NoSingleModel::NotFound) => Ok(None),
        Err(NoSingleModel::Several(files)) => {
            let files = files.join(", ");
            let message = format!("Several files of '{query}' are on this machine. Ask for one of: {files}");
            Err(JobError::new(ErrorCode::InvalidRequest, message).into())
        }
    }
}

/// The stored model that `query` means
pub(crate) fn find(query: &str, catalog: &ModelCatalog) -> Result<ModelEntry> {
    let id = stored_id(query, catalog)?.ok_or_else(|| {
        let message = format!("Model '{query}' is not downloaded on this machine. Download it first (model_download).");
        JobError::new(ErrorCode::NotFound, message)
    })?;
    catalog.get(&id)
}

fn parse(id: &str) -> Result<String> {
    let id = ModelId::parse(id).map_err(|error| JobError::new(ErrorCode::InvalidRequest, error.to_string()))?;
    Ok(id.to_string())
}

/// Download a model from HuggingFace
pub(crate) async fn download(
    model: &str,
    catalog: &ModelCatalog,
    provisioner: &ModelProvisioner,
    job: &JobCtx,
) -> Result<ModelInfo> {
    let id = parse(model)?;
    if catalog.contains(&id) {
        return Err(JobError::new(ErrorCode::Conflict, format!("Model '{id}' already exists")).into());
    }
    let entry = provisioner.provision(&id, job).await?;
    let result = info(&entry);
    catalog.add(entry)?;
    Ok(result)
}

/// List the models on this machine
pub(crate) fn list(catalog: &ModelCatalog) -> ModelList {
    let models = catalog.list();
    ModelList { models: models.iter().filter(|m| m.status == ArtifactStatus::Available).map(info).collect() }
}

/// Show one model
pub(crate) fn get(query: &str, catalog: &ModelCatalog) -> Result<ModelInfo> {
    Ok(info(&find(query, catalog)?))
}

/// Delete a model and its file
pub(crate) fn delete(query: &str, catalog: &ModelCatalog) -> Result<()> {
    let id = match stored_id(query, catalog)? {
        Some(id) => id,
        // The catalog does not list a model with broken or missing metadata, but its folder can go.
        None => parse(query)?,
    };
    catalog.remove(&id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repository_means_its_only_file_on_this_machine() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = ModelCatalog::with_dir(dir.path().to_path_buf()).unwrap();
        let add = |id: &str| {
            let path = dir.path().join("model.gguf");
            catalog.add(ModelEntry::new(id.to_string(), id.to_string(), path, 1)).unwrap();
        };
        let error = |query: &str| find(query, &catalog).unwrap_err().to_string();

        assert!(error("org/repo").contains("is not downloaded on this machine"));
        add("org/repo:a.gguf");
        assert_eq!(find("hf:org/repo", &catalog).unwrap().id, "org/repo:a.gguf");
        add("org/repo:b.gguf");
        assert!(error("org/repo").contains("org/repo:a.gguf, org/repo:b.gguf"));
        assert_eq!(find("org/repo:b.gguf", &catalog).unwrap().id, "org/repo:b.gguf");
    }

    #[test]
    fn delete_takes_what_find_finds_and_models_without_usable_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let catalog = ModelCatalog::with_dir(dir.path().to_path_buf()).unwrap();
        let folder = |name: &str| dir.path().join(name);
        for file in ["a", "b"] {
            let id = format!("org/repo:{file}.gguf");
            catalog.add(ModelEntry::new(id.clone(), id, folder("model.gguf"), 1)).unwrap();
        }
        std::fs::create_dir(folder("org-cut-a.gguf")).unwrap();
        std::fs::write(folder("org-cut-a.gguf").join("metadata.json"), "{\"artifact\": {").unwrap();
        std::fs::create_dir(folder("org-part-b.gguf")).unwrap();
        std::fs::write(folder("org-part-b.gguf").join("model.gguf"), "x").unwrap();

        assert!(delete("org/repo", &catalog).unwrap_err().to_string().contains("Several files"));
        assert!(delete("org/none:x.gguf", &catalog).is_err());
        assert!(delete("..", &catalog).is_err());
        for id in ["org/repo:a.gguf", "hf:org/repo", "hf:org/cut:a.gguf", "org/part:b.gguf"] {
            delete(id, &catalog).unwrap();
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
