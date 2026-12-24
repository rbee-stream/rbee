// ROCm GPU worker binary
//!
//! Uses AMD ROCm for GPU inference with strict device residency.
//! This binary is feature-gated to ROCm backend only.
//!
//! Created by:

use anyhow::Result;
use clap::Parser;
use llm_worker_rbee::{backend::CandleInferenceBackend, setup_worker_with_backend, HttpServer};

/// CLI arguments for ROCm worker daemon
#[derive(Parser, Debug)]
#[command(name = "llorch-rocm-candled")]
#[command(about = "AMD ROCm GPU Candle-based multi-model worker daemon")]
struct Args {
    /// Worker ID (UUID) - assigned by pool-managerd
    #[arg(long)]
    worker_id: String,

    /// Model file path (GGUF or `SafeTensors` format)
    #[arg(long)]
    model: String,

    /// Model reference (e.g., "hf:tinyllama-1.1b-chat-v1.0.Q4_K_M.gguf")
    /// Model reference the hive reads from the command line
    #[arg(long)]
    model_ref: Option<String>,

    /// HTTP server port - assigned by pool-managerd
    #[arg(long)]
    port: u16,

    /// Accepted but not used: a hive of 0.1.x passes it
    #[arg(long, hide = true)]
    #[allow(dead_code)]
    hive_url: Option<String>,

    /// ROCm device ID (default: 0)
    #[arg(long, default_value = "0")]
    rocm_device: usize,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    // Initialize tracing (JSON format for structured logging)
    tracing_subscriber::fmt().with_target(false).json().init();

    let args = Args::parse();

    tracing::info!(
        worker_id = %args.worker_id,
        model = %args.model,
        model_ref = ?args.model_ref,
        port = args.port,
        rocm_device = args.rocm_device,
        backend = "rocm",
        "Starting llorch-rocm-candled"
    );

    // ============================================================
    // STEP 1: Load model to ROCm GPU
    // ============================================================
    // Load model with auto-detected architecture
    // Device is compile-time (ROCm), GPU ID passed at runtime
    tracing::info!(model = %args.model, rocm_device = args.rocm_device, "Loading model to ROCm GPU...");
    let mut backend = CandleInferenceBackend::load(&args.model, args.rocm_device)?;
    tracing::info!("Model loaded successfully on ROCm GPU {}", args.rocm_device);

    // ============================================================
    // STEP 2.5: GPU Warmup
    // ============================================================
    // Warmup ROCm GPU to eliminate cold start overhead
    backend.warmup()?;
    tracing::info!("ROCm GPU warmup complete - ready for inference");

    // ============================================================
    // STEP 3: Start HTTP server (runs forever)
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

    // Setup job-based architecture
    let router = setup_worker_with_backend(backend, expected_token);
    let server = HttpServer::new(addr, router).await?;

    tracing::info!("llorch-rocm-candled ready on port {} (ROCm GPU {})", args.port, args.rocm_device);

    // Run forever (until killed by pool-managerd)
    server.run().await?;

    Ok(())
}
