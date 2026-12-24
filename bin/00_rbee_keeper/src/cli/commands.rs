//! Top-level CLI commands
//!

use clap::{Parser, Subcommand};

use super::{HiveLifecycleAction, ModelAction, QueenAction, WorkerAction};

#[derive(Parser)]
#[command(name = "rbee")]
#[command(about = "rbee infrastructure management CLI", version)]
#[command(long_about = "CLI tool for managing queen-rbee, hives, workers, and inference")]
// Made command optional - if no subcommand, launch Tauri GUI
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Show live status of all hives and workers
    /// Queries hive-registry for runtime state (not catalog)
    Status,

    /// Manage queen-rbee daemon
    Queen {
        #[command(subcommand)]
        action: QueenAction,
    },

    /// Hive lifecycle management (start, stop, install, etc.)
    Hive {
        #[command(subcommand)]
        action: HiveLifecycleAction,
    },

    /// Worker management
    Worker {
        /// Hive alias to operate on (defaults to localhost)
        #[arg(long = "hive", default_value = "localhost")]
        hive_id: String,
        #[command(subcommand)]
        action: WorkerAction,
    },

    /// Model management
    Model {
        /// Hive alias to operate on (defaults to localhost)
        #[arg(long = "hive", default_value = "localhost")]
        hive_id: String,
        #[command(subcommand)]
        action: ModelAction,
    },

    /// Run inference
    Infer {
        /// Hive alias to run inference on
        #[arg(long = "hive", default_value = "localhost")]
        hive_id: String,
        /// Model identifier
        #[arg(long)]
        model: String,
        /// Input prompt
        prompt: String,
        /// Maximum tokens to generate
        #[arg(long, default_value = "20")]
        max_tokens: u32,
        /// Sampling temperature
        #[arg(long, default_value = "0.7")]
        temperature: f32,
        /// Nucleus sampling (top_p)
        #[arg(long)]
        top_p: Option<f32>,
        /// Top-k sampling
        #[arg(long)]
        top_k: Option<u32>,
        /// Device type: cpu, cuda, or metal (filters compatible workers)
        #[arg(long)]
        device: Option<String>,
        /// Specific worker ID to use
        #[arg(long)]
        worker_id: Option<String>,
        /// Stream tokens as generated
        #[arg(long, default_value = "true")]
        stream: bool,
    },
    // ============================================================================
    // ============================================================================
    // Sync, PackageStatus, Validate, Migrate removed (SSH/remote operations)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removed_commands_are_unknown() {
        for args in [
            &["rbee", "model", "preload", "x"][..],
            &["rbee", "model", "unpreload", "x"],
            &["rbee", "hive-jobs", "worker-list"],
            &["rbee", "self-check"],
            &["rbee", "queen-check"],
        ] {
            let error = Cli::try_parse_from(args).err().expect("command still exists");
            assert_eq!(error.kind(), clap::error::ErrorKind::InvalidSubcommand, "{args:?}");
        }
    }

    #[test]
    fn worker_has_the_process_commands() {
        for args in [
            &["rbee", "worker", "--hive", "gpu", "spawn", "--model", "m", "--worker", "cuda", "--device", "1"][..],
            &["rbee", "worker", "process", "list"],
            &["rbee", "worker", "process", "get", "42"],
            &["rbee", "worker", "process", "delete", "42"],
        ] {
            assert!(Cli::try_parse_from(args).is_ok(), "{args:?}");
        }
    }
}
