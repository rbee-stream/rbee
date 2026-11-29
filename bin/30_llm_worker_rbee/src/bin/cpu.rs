// Audited 2025-10-18 - ⚠️ KNOWN ISSUE - Secrets in env vars (line 101)

//! CPU-only worker binary
//!
//! Uses MKL (Linux/Windows) or Accelerate (macOS) for CPU inference.
//! This binary is feature-gated to CPU backend only.
//!
//! Created by:
//! Modified by: (updated for multi-model support)

use anyhow::Result;
use clap::Parser;
use llm_worker_rbee::{backend::CandleInferenceBackend, setup_worker_with_backend, HttpServer};

/// CLI arguments for CPU worker daemon
#[derive(Parser, Debug)]
#[command(name = "llorch-cpu-candled")]
#[command(about = "CPU-only Candle-based multi-model worker daemon")]
struct Args {
    /// Worker ID (UUID) - assigned by pool-managerd
    #[arg(long)]
    worker_id: String,

    /// Model file path (GGUF or `SafeTensors` format)
    #[arg(long)]
    model: String,

    /// Model reference (e.g., "hf:tinyllama-1.1b-chat-v1.0.Q4_K_M.gguf")
    #[arg(long)]
    model_ref: String,

    /// HTTP server port - assigned by pool-managerd
    #[arg(long)]
    port: u16,

    /// Hive URL - where to send heartbeats
    #[arg(long)]
    hive_url: String,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    // Initialize tracing (JSON format for structured logging)
    tracing_subscriber::fmt().with_target(false).json().init();

    let args = Args::parse();

    tracing::info!(
        worker_id = %args.worker_id,
        model = %args.model,
        port = args.port,
        backend = "cpu",
        "Starting llorch-cpu-candled"
    );

    // ============================================================
    // STEP 1: Load model to memory
    // ============================================================
    // Load model with auto-detected architecture
    // Device is compile-time (CPU), no runtime selection
    tracing::info!(model = %args.model, "Loading model...");
    let backend = CandleInferenceBackend::load(&args.model)?;
    tracing::info!("Model loaded successfully");

    // ============================================================
    // STEP 3: Start heartbeat task
    // ============================================================
    tracing::info!("Starting heartbeat task");

    let worker_info = worker_contract::WorkerInfo {
        id: args.worker_id.clone(),
        model_id: args.model_ref.clone(),
        device: "cpu:0".to_string(),
        port: args.port,
        status: worker_contract::WorkerStatus::Ready,
        implementation: "llm-worker-rbee-cpu".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    };

    let _heartbeat_handle =
        llm_worker_rbee::heartbeat::start_heartbeat_task(worker_info, args.hive_url.clone());
    tracing::info!("Heartbeat task started (30s interval)");

    // ============================================================
    // STEP 4: Start HTTP server (runs forever)
    // ============================================================
    tracing::info!("Worker ready, starting HTTP server");

    let addr = env_config::worker_bind_addr(args.port);

    // Load API token for authentication
    let expected_token = env_config::worker_api_token();
    if expected_token.is_empty() {
        tracing::info!("⚠️  No RBEE_TOKEN / LLORCH_API_TOKEN set - requests are not authenticated");
    }

    if !expected_token.is_empty() {
        tracing::info!("✅ API token loaded (authentication enabled)");
    }

    // Use helper to setup job-based architecture
    let router = setup_worker_with_backend(backend, expected_token);
    let server = HttpServer::new(addr, router).await?;

    tracing::info!("llorch-cpu-candled ready on port {}", args.port);

    // Run forever (until killed by pool-managerd)
    server.run().await?;

    Ok(())
}
