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
    /// Show the machines of the queen, whether it reaches them, and their workers
    Status,

    /// The queen of this machine
    Queen {
        #[command(subcommand)]
        action: QueenAction,
    },

    /// The hives and the list of machines (start, stop, install, add, etc.)
    Hive {
        #[command(subcommand)]
        action: HiveLifecycleAction,
    },

    /// Worker management
    Worker {
        /// Machine to operate on, as in `rbee hive list` (defaults to localhost)
        #[arg(long = "hive", default_value = "localhost", global = true)]
        hive_id: String,
        #[command(subcommand)]
        action: WorkerAction,
    },

    /// Model management
    Model {
        /// Machine to operate on, as in `rbee hive list` (defaults to localhost)
        #[arg(long = "hive", default_value = "localhost", global = true)]
        hive_id: String,
        #[command(subcommand)]
        action: ModelAction,
    },

    /// Run inference
    Infer {
        /// Machine to run inference on, as in `rbee status` (default: the queen chooses)
        #[arg(long = "hive")]
        hive_id: Option<String>,
        /// Model identifier
        #[arg(long)]
        model: String,
        /// Input prompt
        prompt: String,
        /// Maximum tokens to generate (default: the worker's, 512)
        #[arg(long)]
        max_tokens: Option<u32>,
        /// Sampling temperature (default: the worker's, 1.0)
        #[arg(long)]
        temperature: Option<f32>,
        /// Nucleus sampling (top_p)
        #[arg(long)]
        top_p: Option<f32>,
        /// Top-k sampling
        #[arg(long)]
        top_k: Option<u32>,
        /// Worker to use, as in `rbee status` (default: the queen chooses)
        #[arg(long)]
        worker_id: Option<String>,
    },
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
            &["rbee", "queen", "install"],
            &["rbee", "queen", "uninstall"],
            &["rbee", "queen", "rebuild"],
            &["rbee", "hive", "rebuild"],
            &["rbee", "worker", "available"],
            &["rbee", "worker", "get", "llm-worker-rbee-cpu"],
        ] {
            let error = Cli::try_parse_from(args).err().expect("command still exists");
            assert_eq!(error.kind(), clap::error::ErrorKind::InvalidSubcommand, "{args:?}");
        }
    }

    #[test]
    fn a_worker_is_started_listed_and_stopped() {
        for args in [
            &["rbee", "worker", "--hive", "gpu", "spawn", "--model", "m", "--worker", "cuda", "--device", "1"][..],
            &["rbee", "worker", "list"],
            &["rbee", "worker", "stop", "cuda1-7f3a"],
            &["rbee", "worker", "installed"],
            &["rbee", "worker", "spawn", "--model", "m"],
            &["rbee", "worker", "install", "cuda"],
            &["rbee", "worker", "remove", "cuda"],
        ] {
            assert!(Cli::try_parse_from(args).is_ok(), "{args:?}");
        }
    }

    #[test]
    fn a_machine_can_be_named_before_and_after_the_action() {
        for (args, expected) in [
            (&["rbee", "model", "list"][..], "localhost"),
            (&["rbee", "model", "--hive", "gpu", "list"], "gpu"),
            (&["rbee", "model", "list", "--hive", "gpu"], "gpu"),
            (&["rbee", "worker", "--hive", "gpu", "stop", "w"], "gpu"),
            (&["rbee", "worker", "stop", "w", "--hive", "gpu"], "gpu"),
        ] {
            match Cli::try_parse_from(args).unwrap().command {
                Some(Commands::Model { hive_id, .. } | Commands::Worker { hive_id, .. }) => {
                    assert_eq!(hive_id, expected, "{args:?}")
                }
                _ => panic!("{args:?}"),
            }
        }
    }
}
