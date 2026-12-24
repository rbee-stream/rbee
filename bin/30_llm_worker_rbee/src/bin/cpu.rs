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
use llm_worker_rbee::settings::Settings;
use llm_worker_rbee::{args::CpuArgs, backend::CandleInferenceBackend, setup_worker_with_backend, HttpServer};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    // Initialize tracing (JSON format for structured logging)
    tracing_subscriber::fmt().with_target(false).json().init();

    let args = CpuArgs::parse();
    // Before the model, which takes long to load
    let settings = Settings::from_env(args.port)?;
    if settings.token.is_empty() {
        tracing::info!("No RBEE_TOKEN set: requests are not authenticated");
    }

    tracing::info!(
        worker_id = %args.worker_id,
        model = %args.model,
        model_ref = %args.model_ref,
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
    // STEP 3: Start HTTP server (runs forever)
    // ============================================================
    tracing::info!("Worker ready, starting HTTP server");

    let router = setup_worker_with_backend(backend, settings.token);
    let server = HttpServer::new(settings.addr, router).await?;

    tracing::info!("llorch-cpu-candled ready on port {}", args.port);

    // Run forever (until killed by pool-managerd)
    server.run().await?;

    Ok(())
}
