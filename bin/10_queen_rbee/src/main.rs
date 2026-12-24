//! queen-rbee - Orchestrator Daemon
//!
//! Health endpoint active on GET /health
//!
//! # Happy Flow
//! "The queen bee wakes up and immediately starts the http server."
//! Port 7833 (default) - rbee-keeper checks GET /health to see if queen is running

use queen_rbee::{http, job_router};

mod discovery; // Hive discovery module

// Build metadata via shadow-rs
use shadow_rs::shadow;
shadow!(build);

use anyhow::Result; // Import Result for main function
use axum::{
    routing::{get, post},
};
use clap::Parser;
use rbee_jobs::Jobs;
use tower_http::cors::{Any, CorsLayer}; // CORS support for web UI
use std::sync::Arc;

#[derive(Parser, Debug)]
#[command(name = "queen-rbee")]
#[command(about = "rbee Orchestrator Daemon - Job scheduling and hive management")]
#[command(version)]
struct Args {
    /// HTTP server port (can also be set via QUEEN_PORT env var)
    #[arg(short, long)]
    port: Option<u16>,

    /// Print build information and exit
    #[arg(long, hide = true)]
    build_info: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    // Handle --build-info flag
    if args.build_info {
        println!("{}", build::BUILD_RUST_CHANNEL);
        std::process::exit(0);
    }

    // Use env-config for port with CLI override
    let port = args.port.unwrap_or_else(env_config::queen_port);
    
    tracing::info!("Queen-rbee starting on port {}", port);

    // No config loading (file-based config deprecated)

    // Initialize telemetry registry (RAM) for runtime state
    let telemetry = Arc::new(queen_rbee_telemetry_registry::TelemetryRegistry::new());

    // Heartbeat events for the web UI; hive subscriptions publish into it
    let (event_tx, _) = tokio::sync::broadcast::channel(100);

    let state = job_router::QueenState::new(telemetry.clone());

    // Remote hives from RBEE_HIVES
    discovery::connect_configured_hives(state.http.clone(), telemetry.clone(), event_tx.clone());

    // Start HTTP server
    let addr = env_config::bind_addr(port);
    let router = create_router(state, event_tx);

    tracing::info!("Listening on http://{}", addr);

    tracing::info!("Ready to accept connections");

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, router).await.map_err(|e| {
        tracing::error!("Server error: {}", e);
        anyhow::anyhow!("Server failed: {}", e)
    })
}

/// Create HTTP router
///
/// Currently health, shutdown, job, and heartbeat endpoints are active.
fn create_router(
    state: job_router::QueenState,
    event_tx: tokio::sync::broadcast::Sender<rbee_contract::QueenEvent>,
) -> axum::Router {
    // Create states for HTTP endpoints
    let heartbeat_state = http::HeartbeatState {
        worker_registry: state.hive_registry.clone(),
        hive_registry: state.hive_registry.clone(),
        event_tx, // Broadcast channel for real-time events
        http: state.http.clone(),
    };

    let jobs = Jobs::default();
    let job_state = state.clone();
    let job_routes = rbee_jobs::routes(jobs.clone(), move |request| job_router::accept(&jobs, &job_state, request));

    // Hives are removed immediately when SSE connection closes
    // No stale entries exist in connection-based tracking

    let cors = CorsLayer::new()
        .allow_origin(Any) // Allow any origin for development
        .allow_methods(Any) // Allow any HTTP method
        .allow_headers(Any); // Allow any headers

    // Log build mode for debugging
    #[cfg(debug_assertions)]
    {
        eprintln!("🔧 [QUEEN] Running in DEBUG mode");
        eprintln!("   - / → Embedded static files (may be stale, rebuild to update)");
    }
    
    #[cfg(not(debug_assertions))]
    {
        eprintln!("🚀 [QUEEN] Running in RELEASE mode");
        eprintln!("   - / → Embedded static files (production)");
    }

    // Create API router first (takes priority over static files)
    let api_router = axum::Router::new()
        // Health check (no /v1 prefix for compatibility)
        .route("/health", get(http::handle_health))
        // V1 API endpoints (matches API_REFERENCE.md)
        .route("/v1/shutdown", post(http::handle_shutdown)) // Graceful shutdown endpoint
        // Hive ready callback (discovery) - triggers SSE subscription
        .route("/v1/hive/ready", post(http::handle_hive_ready)) // One-time discovery callback
        .route("/v1/heartbeats/stream", get(http::handle_heartbeat_stream)) // Live heartbeat streaming for web UI
        .with_state(heartbeat_state)
        // OpenAI-compatible API
        .route("/v1/models", get(http::handle_list_models))
        .route("/v1/chat/completions", post(http::handle_chat_completions))
        .with_state(state)
        .merge(job_routes);

    // Merge API routes with static file serving
    // API routes take priority - static files are fallback
    api_router
        .merge(http::create_static_router())
        .layer(cors) // Apply CORS layer to all routes
        .layer(rbee_jobs::protocol_layer(env!("CARGO_PKG_VERSION")))
}
