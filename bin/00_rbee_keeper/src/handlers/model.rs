//! Model command handlers

/// Default test model for development and testing
/// 
/// TinyLlama-1.1B-Chat-v1.0 (Q4_K_M quantization)
/// - Size: ~600 MB
/// - VRAM: ~1 GB (with 2K context)
/// - Perfect for testing model download/list/delete operations
const DEFAULT_TEST_MODEL: &str = "TheBloke/TinyLlama-1.1B-Chat-v1.0-GGUF:tinyllama-1.1b-chat-v1.0.Q4_K_M.gguf";

use anyhow::{bail, Result};
use clap::Subcommand;
use rbee_contract::{resolve, HiveOperation, ModelInfo, ModelList, NoSingleModel};

use crate::job_client::{hive_client, run_on_hive};

#[derive(Subcommand)]
pub enum ModelAction {
    /// Download a model from HuggingFace
    /// 
    /// If no model is specified, downloads the default test model (TinyLlama-1.1B-Chat-v1.0).
    /// This is perfect for testing and development.
    #[command(visible_alias = "dl")]
    Download {
        /// Model identifier (e.g., "meta-llama/Llama-3.2-1B")
        /// 
        /// Defaults to TinyLlama-1.1B-Chat-v1.0 (Q4_K_M, ~600MB) if not specified.
        /// This allows quick testing with: ./rbee model download
        model: Option<String>,
    },
    
    /// List all downloaded models
    #[command(visible_alias = "ls")]
    List,
    
    /// Show details of a specific model
    /// 
    /// If no model is specified, shows details for the default test model (TinyLlama-1.1B-Chat-v1.0).
    #[command(visible_alias = "show")]
    Get {
        /// Model ID
        /// 
        /// Defaults to TinyLlama-1.1B-Chat-v1.0 (Q4_K_M) if not specified.
        id: Option<String>,
    },
    
    /// Remove a model from the catalog
    /// 
    /// If no model is specified, deletes the default test model
    #[command(visible_alias = "rm")]
    Remove {
        /// Model ID to remove (optional, uses default test model if not specified)
        id: Option<String>,
    },
}

pub async fn handle_model(hive_id: String, action: ModelAction) -> Result<()> {
    let or_default = |id: Option<String>| id.unwrap_or_else(|| DEFAULT_TEST_MODEL.to_string());
    let operation = match action {
        ModelAction::Download { model } => HiveOperation::ModelDownload { model: or_default(model) },
        ModelAction::List => HiveOperation::ModelList,
        ModelAction::Get { id } => {
            let job = hive_client(&hive_id)?.start(&HiveOperation::ModelList).await?;
            let models: ModelList = job.finish(|_| ()).await?;
            println!("{}", serde_json::to_string_pretty(pick(&models, &or_default(id))?)?);
            return Ok(());
        }
        ModelAction::Remove { id } => HiveOperation::ModelDelete { id: or_default(id) },
    };

    run_on_hive(&hive_id, operation).await
}

/// The model of the list that `id` means
fn pick<'a>(models: &'a ModelList, id: &str) -> Result<&'a ModelInfo> {
    let found = match resolve(id, models.models.iter().map(|model| model.id.as_str())) {
        Ok(found) => found,
        Err(NoSingleModel::NotFound) => bail!("Model '{id}' is not on this machine"),
        Err(NoSingleModel::Several(files)) => {
            bail!("Several files of '{id}' are on this machine. Ask for one of: {}", files.join(", "))
        }
    };
    Ok(models.models.iter().find(|model| model.id == found).expect("it is one of them"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbee_contract::ModelState;

    #[test]
    fn get_shows_the_model_that_is_meant() {
        let model = |id: &str| ModelInfo {
            id: id.into(),
            name: "".into(),
            size: 1,
            state: ModelState::Ready,
            percent: None,
            job_id: None,
            used_by: vec![],
        };
        let models = ModelList { models: ["a/b:x", "a/b:y", "a/c:x"].map(model).into() };
        assert_eq!(pick(&models, "hf:a/c").unwrap().id, "a/c:x");
        assert_eq!(pick(&models, "a/b:y").unwrap().id, "a/b:y");
        assert!(pick(&models, "a/b").unwrap_err().to_string().ends_with("a/b:x, a/b:y"));
        assert!(pick(&models, "a/d").unwrap_err().to_string().contains("'a/d' is not on this machine"));
    }
}
