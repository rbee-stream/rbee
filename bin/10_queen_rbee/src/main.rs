//! queen-rbee - Orchestrator Daemon
//!
//! Health endpoint active on GET /health
//!
//! # Happy Flow
//! "The queen bee wakes up and immediately starts the http server."
//! Port 7833 (default) - rbee-keeper checks GET /health to see if queen is running

use queen_rbee::http;

mod discovery; // Hive discovery module

// Build metadata via shadow-rs
use shadow_rs::shadow;
shadow!(build);

use anyhow::Result; // Import Result for main function
use axum::{
    routing::{delete, get, post},
};
use clap::Parser;
use job_server::JobRegistry;
use observability_narration_core::n;
use tower_http::cors::{Any, CorsLayer}; // CORS support for web UI
use std::sync::Arc;

// Local narration factory for main.rs
// Operations module doesn't exist yet
// use crate::operations::*;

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

    // Initialize SSE sink for distributed narration

    // Use env-config for port with CLI override
    let port = args.port.unwrap_or_else(env_config::queen_port);
    
    n!("start", "Queen-rbee starting on port {} (localhost-only mode)", port);

    // No config loading (file-based config deprecated)

    // Initialize job registry for dual-call pattern
    // Generic over String for now (will stream text tokens)
    let job_server: Arc<JobRegistry<String>> = Arc::new(JobRegistry::new());

    // Initialize telemetry registry (RAM) for runtime state
    let telemetry = Arc::new(queen_rbee_telemetry_registry::TelemetryRegistry::new());

    // TODO: Initialize other registries when migrated
    // - beehive_registry (SQLite catalog + RAM registry)
    // - model_registry (SQLite catalog + RAM registry)

    // Start hive discovery after 5s delay
    // Use env-config for URL construction
    let queen_url = env_config::queen_url();
    tokio::spawn(async move {
        if let Err(e) = discovery::discover_hives_on_startup(&queen_url).await {
            n!("discovery_error", "❌ Hive discovery failed: {}", e);
        }
    });

    // Start HTTP server
    let addr = env_config::bind_addr(port);
    let router = create_router(job_server, telemetry);

    n!("listen", "Listening on http://{}", addr);

    n!("ready", "Ready to accept connections");

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, router).await.map_err(|e| {
        n!("error", "Server error: {}", e);
        anyhow::anyhow!("Server failed: {}", e)
    })
}

/// Create HTTP router
///
/// Currently health, shutdown, job, and heartbeat endpoints are active.
/// TODO: Uncomment http::routes::create_router() when registries are migrated
fn create_router(
    job_server: Arc<JobRegistry<String>>,
    telemetry: Arc<queen_rbee_telemetry_registry::TelemetryRegistry>,
) -> axum::Router {
    // Create states for HTTP endpoints
    let job_state = http::SchedulerState {
        registry: job_server,
        hive_registry: telemetry.clone(),
    };

    // Create broadcast channel for real-time heartbeat events
    // Capacity of 100 events - if clients are slow, old events are dropped
    let (event_tx, _) = tokio::sync::broadcast::channel(100);

    let heartbeat_state = http::HeartbeatState {
        worker_registry: telemetry.clone(),
        hive_registry: telemetry.clone(),
        event_tx, // Broadcast channel for real-time events
    };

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
        eprintln!("   - /dev/{{*path}} → Proxy to Vite dev server (port 7834)");
        eprintln!("   - / → Embedded static files (may be stale, rebuild to update)");
    }
    
    #[cfg(not(debug_assertions))]
    {
        eprintln!("🚀 [QUEEN] Running in RELEASE mode");
        eprintln!("   - / → Embedded static files (production)");
        eprintln!("   - /dev/{{*path}} → Proxy to Vite (for development only)");
    }

    // Create API router first (takes priority over static files)
    let api_router = axum::Router::new()
        // Health check (no /v1 prefix for compatibility)
        .route("/health", get(http::handle_health))
        // V1 API endpoints (matches API_REFERENCE.md)
        .route("/v1/shutdown", post(http::handle_shutdown)) // Graceful shutdown endpoint
        .route("/v1/info", get(http::handle_info)) // /CLEANUP: Queen info (service discovery + build info)
        // Hive ready callback (discovery) - triggers SSE subscription
        .route("/v1/hive/ready", post(http::handle_hive_ready)) // One-time discovery callback
        .route("/v1/heartbeats/stream", get(http::handle_heartbeat_stream)) // Live heartbeat streaming for web UI
        .with_state(heartbeat_state)
        .route("/v1/jobs", post(http::handle_create_job))
        .with_state(job_state.clone())
        .route("/v1/jobs/{job_id}/stream", get(http::handle_stream_job))
        .with_state(job_state.clone())
        .route("/v1/jobs/{job_id}", delete(http::handle_cancel_job))
        .with_state(job_state.clone())
        // OpenAI-compatible API
        .route("/v1/models", get(http::handle_list_models))
        .with_state(job_state.clone())
        .route("/v1/chat/completions", post(http::handle_chat_completions))
        .with_state(job_state);

    // Development proxy - forwards /dev/* to Vite dev server (port 7834)
    // CRITICAL: Axum requires {*path} syntax for wildcard capture, NOT *path
    // Using *path will panic: "Path segments must not start with `*`"
    // CRITICAL: Must be added BEFORE static router merge, otherwise static fallback catches it!
    // CRITICAL: Need both /dev and /dev/{*path} to handle root and subpaths
    let api_router = api_router
        .route("/dev", get(http::dev_proxy_handler))
        .route("/dev/", get(http::dev_proxy_handler))
        .route("/dev/{*path}", get(http::dev_proxy_handler));

    // Merge API routes with static file serving
    // API routes take priority - static files are fallback
    api_router.merge(http::create_static_router()).layer(cors) // Apply CORS layer to all routes
}
