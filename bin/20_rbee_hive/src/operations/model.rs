//! Model operations: download, list, get and delete

use anyhow::Result;
use observability_narration_core::{n, sse_sink::emit_data};
use rbee_contract::{resolve, ModelId, ModelInfo, ModelList, ModelState, NoSingleModel};
use rbee_hive_artifact_catalog::{ArtifactCatalog, ArtifactProvisioner, ArtifactStatus};
use rbee_hive_model_catalog::{ModelCatalog, ModelEntry};
use rbee_hive_model_provisioner::ModelProvisioner;
use tokio_util::sync::CancellationToken;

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
            anyhow::bail!("Several files of '{}' are on this machine. Ask for one of: {}", query, files.join(", "))
        }
    }
}

/// The stored model that `query` means
pub(crate) fn find(query: &str, catalog: &ModelCatalog) -> Result<ModelEntry> {
    let id = stored_id(query, catalog)?.ok_or_else(|| {
        anyhow::anyhow!("Model '{}' is not downloaded on this machine. Download it first (model_download).", query)
    })?;
    catalog.get(&id)
}

/// Download a model from HuggingFace
pub async fn download(
    model: &str,
    catalog: &ModelCatalog,
    provisioner: &ModelProvisioner,
    job_id: &str,
    cancel_token: CancellationToken,
) -> Result<()> {
    let id = ModelId::parse(model)?.to_string();
    n!("model_download_start", "📥 Downloading model '{}'", id);

    if catalog.contains(&id) {
        n!("model_download_exists", "⚠️  Model '{}' already exists in catalog", id);
        return Err(anyhow::anyhow!("Model '{}' already exists", id));
    }

    let entry = provisioner.provision(&id, job_id, cancel_token).await?;
    let result = info(&entry);
    catalog.add(entry)?;

    emit_data(job_id, "model_download", serde_json::to_value(result)?);
    n!("model_download_complete", "✅ Model '{}' downloaded and added to catalog", id);
    Ok(())
}

/// List the models on this machine
pub fn list(catalog: &ModelCatalog, job_id: &str) -> Result<()> {
    n!("model_list_start", "📋 Listing models");

    let stored = catalog.list();
    let models: Vec<ModelInfo> = stored.iter().filter(|m| m.status == ArtifactStatus::Available).map(info).collect();

    n!("model_list_result", "Found {} model(s)", models.len());
    let rows = models.iter().map(serde_json::to_value).collect::<Result<Vec<_>, _>>()?;
    if rows.is_empty() {
        n!("model_list_empty", "No models found. Download a model with: ./rbee model download <model-id>");
    } else {
        n!("model_list_table", table: &rows);
    }

    emit_data(job_id, "model_list", serde_json::to_value(ModelList { models })?);
    n!("model_list_complete", "✅ Model list operation complete");
    Ok(())
}

/// Show one model
pub fn get(query: &str, catalog: &ModelCatalog, job_id: &str) -> Result<()> {
    n!("model_get_start", "🔍 Getting model '{}'", query);

    let model = find(query, catalog)?;
    n!("model_get_found", "✅ Model: {} | Name: {} | Path: {}", model.id, model.name, model.path.display());
    emit_data(job_id, "model_get", serde_json::to_value(info(&model))?);
    Ok(())
}

/// Delete a model and its file
pub fn delete(query: &str, catalog: &ModelCatalog) -> Result<()> {
    n!("model_delete_start", "🗑️  Deleting model '{}'", query);

    let id = match stored_id(query, catalog)? {
        Some(id) => id,
        // The catalog does not list a model with broken or missing metadata, but its folder can go.
        None => ModelId::parse(query)?.to_string(),
    };
    catalog.remove(&id)?;
    n!("model_delete_complete", "✅ Model '{}' deleted successfully", id);
    Ok(())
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
