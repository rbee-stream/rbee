// Purpose: rbee-hive binary entry point (DAEMON ONLY - NO CLI!)
// Status: Basic HTTP daemon with heartbeat - ready for worker management implementation

//! rbee-hive
//!
//! Daemon for managing LLM worker instances on a single machine

mod heartbeat; // Re-enabled hive heartbeat
mod http;
mod job_router;

// Build metadata via shadow-rs
use shadow_rs::shadow;
shadow!(build);

use tower_http::cors::{AllowOrigin, CorsLayer}; // CORS support for web UI

use axum::{
    routing::{get, post},
    Json,
    Router,
};
use clap::Parser;
use rbee_contract::{Capabilities, HealthStatus, HiveEvent, HiveInfo, OperationalStatus};
use rbee_hive_artifact_catalog::ArtifactCatalog; // Trait for catalog methods
use rbee_hive_model_catalog::ModelCatalog; // Model catalog
use rbee_hive_model_provisioner::ModelProvisioner; // Model provisioner for downloads
use rbee_hive_worker_catalog::WorkerCatalog; // Worker catalog
use rbee_jobs::Jobs;
use std::sync::Arc;
use tokio::sync::broadcast; // For SSE broadcast channel

#[derive(Parser, Debug)]
#[command(name = "rbee-hive")]
#[command(about = "rbee Hive Daemon - Worker and model management")]
#[command(version)]
struct Args {
    /// HTTP server port (can also be set via HIVE_PORT env var)
    #[arg(short, long)]
    port: Option<u16>,

    /// Queen URL for heartbeat reporting (can also be set via HIVE_QUEEN_URL env var)
    #[arg(long)]
    queen_url: Option<String>,

    /// Hive ID/alias (can also be set via HIVE_ID env var)
    #[arg(long)]
    hive_id: Option<String>,

    /// Print build information and exit
    #[arg(long, hide = true)]
    build_info: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    configure_worker_env();

    // Handle --build-info flag
    if args.build_info {
        println!("{}", build::BUILD_RUST_CHANNEL);
        std::process::exit(0);
    }

    // Use env-config for port/URL/ID with CLI overrides
    let port = args.port.unwrap_or_else(env_config::hive_port);
    let queen_url = args.queen_url.unwrap_or_else(env_config::hive_queen_url);
    let hive_id = args.hive_id.unwrap_or_else(env_config::hive_id);
    
    tracing::info!("🐝 Starting rbee-hive on port {}", port);

    // Initialize model catalog
    let model_catalog = Arc::new(ModelCatalog::new().expect("Failed to initialize model catalog"));

    tracing::info!("📚 Model catalog initialized ({} models)", model_catalog.len());

    // Initialize worker catalog
    let worker_catalog =
        Arc::new(WorkerCatalog::new().expect("Failed to initialize worker catalog"));

    tracing::info!("🔧 Worker catalog initialized ({} binaries)", worker_catalog.len());

    // Initialize model provisioner
    let model_provisioner = Arc::new(
        ModelProvisioner::new().expect("Failed to initialize model provisioner")
    );
    tracing::info!("📥 Model provisioner initialized (HuggingFace)");

    // Create HiveInfo for heartbeat
    let hive_info = HiveInfo {
        id: hive_id.clone(),
        hostname: "127.0.0.1".to_string(),
        port,
        operational_status: OperationalStatus::Ready,
        health_status: HealthStatus::Healthy,
        version: env!("CARGO_PKG_VERSION").to_string(),
    };

    // Create PortAssigner for dynamic worker port allocation
    let port_assigner = port_assigner::PortAssigner::new();

    // Browser pairing and origin policy (see http/auth.rs)
    let auth_state = Arc::new(http::auth::AuthState::new(
        hive_id.clone(),
        http::auth::OriginPolicy::from_env(),
        http::auth::AuthState::default_store_path(),
    ));

    // Create broadcast channel for SSE heartbeat stream
    // Capacity of 100 events - if clients are slow, old events are dropped
    let (heartbeat_tx, _) = broadcast::channel::<HiveEvent>(100);

    let heartbeat_stream_state = Arc::new(http::heartbeat_stream::HeartbeatStreamState {
        hive_info: hive_info.clone(),
        event_tx: heartbeat_tx.clone(),
    });

    // Start telemetry broadcaster (replaces POST loop)
    let _broadcaster_handle = http::heartbeat_stream::start_telemetry_broadcaster(
        hive_info.clone(),
        heartbeat_tx,
    );

    tracing::info!("SSE telemetry broadcaster started");

    let hive_state = job_router::HiveState { model_catalog, model_provisioner, worker_catalog, port_assigner };
    let jobs = Jobs::default();
    let job_routes = rbee_jobs::routes(jobs.clone(), move |operation| job_router::accept(&jobs, &hive_state, operation));

    // Log debug mode status
    #[cfg(debug_assertions)]
    {
        eprintln!("🔧 [HIVE] Running in DEBUG mode");
        eprintln!("   - / → Static files (if built)");
    }
    #[cfg(not(debug_assertions))]
    {
        eprintln!("🚀 [HIVE] Running in RELEASE mode");
        eprintln!("   - / → Embedded static files (production)");
    }

    let mut app = Router::new()
        .route("/health", get(health_check))
        .route("/v1/capabilities", get(get_capabilities))
        // SSE heartbeat stream (for Queen and Hive SDK)
        .route("/v1/heartbeats/stream", get(http::handle_heartbeat_stream))
        .with_state(heartbeat_stream_state)
        .route("/v1/shutdown", post(http::handle_shutdown)) // Graceful shutdown endpoint
        .merge(job_routes);

    // Browser pairing: POST /v1/pair trades the printed code for a bearer token
    let pair_router = Router::new()
        .route("/v1/pair", post(http::auth::handle_pair).delete(http::auth::handle_unpair))
        .route("/v1/pair/code", get(http::auth::handle_pair_code))
        .with_state(auth_state.clone());
    app = app.merge(pair_router);

    // Merge static router AFTER API routes so API takes priority
    // Static router has fallback handler for SPA routing
    let static_router = http::create_static_router();
    app = app.merge(static_router);

    // Token check for website callers on /v1/jobs, /v1/shutdown, /v1/capabilities.
    // Non-browser clients (keeper CLI, queen) and the hive's own UI are unaffected.
    app = app.layer(axum::middleware::from_fn_with_state(
        auth_state.clone(),
        http::auth::require_token,
    ));

    // CORS answers only allow-listed origins (rbee.stream, its localhost dev server, the
    // Tauri keeper, and rbee's UI dev servers in debug builds). It is outside the token check
    // so preflights and 401/403 responses carry CORS headers.
    let cors_policy = auth_state.policy().clone();
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(move |origin, _parts| {
            origin.to_str().map(|o| cors_policy.cors_allows(o)).unwrap_or(false)
        }))
        .allow_methods([
            axum::http::Method::GET,
            axum::http::Method::POST,
            axum::http::Method::DELETE,
            axum::http::Method::OPTIONS,
        ])
        .allow_headers([
            axum::http::header::AUTHORIZATION,
            axum::http::header::CONTENT_TYPE,
            axum::http::header::ACCEPT,
            axum::http::header::CACHE_CONTROL,
            axum::http::HeaderName::from_static("last-event-id"),
        ])
        // Chrome Private Network Access: https://rbee.stream → http://localhost
        .allow_private_network(true)
        .max_age(std::time::Duration::from_secs(600));

    app = app.layer(cors).layer(rbee_jobs::protocol_layer(env!("CARGO_PKG_VERSION")));

    // Loopback by default: the job API has no auth for non-browser callers.
    // A remote hive must opt in with RBEE_BIND_ADDR=0.0.0.0.
    let addr = env_config::bind_addr(port);

    tracing::info!("✅ Listening on http://{}", addr);

    let listener = tokio::net::TcpListener::bind(addr).await?;

    tracing::info!("✅ Hive ready");

    // One-time code for pairing a browser (rbee.stream) with this hive
    auth_state.announce_code();

    // Start heartbeat task with discovery (exponential backoff)
    let _heartbeat_handle = heartbeat::start_heartbeat_task(hive_info, queen_url.clone());

    tracing::info!("💓 Heartbeat task started (sending to {})", queen_url);

    axum::serve(listener, app).await?;

    Ok(())
}

/// Health check endpoint
/// Returns "ok" - used by hive start/stop/status operations
async fn health_check() -> &'static str {
    "ok"
}

/// Capabilities endpoint - returns detected GPU/CPU devices
async fn get_capabilities() -> Json<Capabilities> {
    tracing::info!("📡 Received capabilities request");
    let devices = rbee_hive::devices::detect();
    tracing::info!("📤 Sending capabilities response ({} device(s))", devices.len());
    Json(Capabilities { devices })
}

/// Settings that workers spawned by this hive inherit from its environment.
///
/// Workers already default to the hive's `RBEE_BIND_ADDR` and `RBEE_TOKEN`
/// (see `env_config::worker_bind_addr` / `worker_api_token`); this only makes an
/// explicit `RBEE_TOKEN` win over a stale `LLORCH_API_TOKEN` in the hive's environment.
///
/// Runs before anything else starts, so no other thread reads the environment yet.
fn configure_worker_env() {
    if let Some(token) = env_config::shared_token() {
        std::env::set_var("LLORCH_API_TOKEN", token);
    }
}
