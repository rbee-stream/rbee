//! Command line of the CPU worker, which a hive fills in

use clap::Parser;

/// CLI arguments for CPU worker daemon
#[derive(Parser, Debug)]
#[command(name = "llorch-cpu-candled")]
#[command(about = "CPU-only Candle-based multi-model worker daemon")]
pub struct CpuArgs {
    /// Worker ID (UUID) - assigned by pool-managerd
    #[arg(long)]
    pub worker_id: String,

    /// Model file path (GGUF or `SafeTensors` format)
    #[arg(long)]
    pub model: String,

    /// Model reference (e.g., "hf:tinyllama-1.1b-chat-v1.0.Q4_K_M.gguf")
    #[arg(long)]
    pub model_ref: String,

    /// HTTP server port - assigned by pool-managerd
    #[arg(long)]
    pub port: u16,

    /// Accepted but not used: a hive of 0.1.x passes it
    #[arg(long, hide = true)]
    pub hive_url: Option<String>,
}
