//! Model command handlers

/// Default test model for development and testing
/// 
/// TinyLlama-1.1B-Chat-v1.0 (Q4_K_M quantization)
/// - Size: ~600 MB
/// - VRAM: ~1 GB (with 2K context)
/// - Perfect for testing model download/list/delete operations
const DEFAULT_TEST_MODEL: &str = "TheBloke/TinyLlama-1.1B-Chat-v1.0-GGUF:tinyllama-1.1b-chat-v1.0.Q4_K_M.gguf";

use anyhow::Result;
use clap::Subcommand;
use rbee_contract::{HiveOperation, QueenRequest};

use crate::job_client::{hive_job_url, submit_and_stream_job};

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
        ModelAction::Get { id } => HiveOperation::ModelGet { id: or_default(id) },
        ModelAction::Remove { id } => HiveOperation::ModelDelete { id: or_default(id) },
    };

    // Through the queen when it runs (it knows remote hives), else straight to the hive
    let hive_url = hive_job_url(&hive_id).await;
    submit_and_stream_job(&hive_url, QueenRequest::Hive { hive_id, operation }).await
}
