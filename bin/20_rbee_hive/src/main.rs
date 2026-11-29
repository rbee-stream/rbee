// Purpose: rbee-hive binary entry point (DAEMON ONLY - NO CLI!)
// Status: Basic HTTP daemon with heartbeat and narration - ready for worker management implementation

//! rbee-hive
//!
//! Daemon for managing LLM worker instances on a single machine

mod heartbeat; // Re-enabled hive heartbeat
mod http;
mod job_router;

// Build metadata via shadow-rs
use shadow_rs::shadow;
shadow!(build);

use observability_narration_core::n;
use tower_http::cors::{AllowOrigin, CorsLayer}; // CORS support for web UI

use axum::{
    extract::{Query, State}, // Query for queen_url parameter, State for HiveState
    routing::{delete, get, post},
    Json,
    Router,
};
use clap::Parser;
use job_server::JobRegistry;
use rbee_hive_artifact_catalog::ArtifactCatalog; // Trait for catalog methods
use rbee_hive_model_catalog::ModelCatalog; // Model catalog
use rbee_hive_model_provisioner::ModelProvisioner; // Model provisioner for downloads
use rbee_hive_worker_catalog::WorkerCatalog; // Worker catalog
use serde::{Deserialize, Serialize}; // Deserialize for CapabilitiesQuery
use std::sync::atomic::{AtomicBool, Ordering}; // Atomic for heartbeat control
use std::sync::Arc;
use tokio::sync::RwLock; // RwLock for dynamic queen_url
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

    // Tracing subscriber initialization removed
    // The narration system handles its own output formatting
    // We don't need to suppress tracing since narration uses its own channels

    // Use env-config for port/URL/ID with CLI overrides
    let port = args.port.unwrap_or_else(env_config::hive_port);
    let queen_url = args.queen_url.unwrap_or_else(env_config::hive_queen_url);
    let hive_id = args.hive_id.unwrap_or_else(env_config::hive_id);
    
    // This automatically goes through job-scoped SSE (if in job context)
    // and uses centralized formatting
    n!("startup", "🐝 Starting rbee-hive on port {}", port);

    // Initialize job registry for dual-call pattern
    let job_registry: Arc<JobRegistry<String>> = Arc::new(JobRegistry::new());

    // Initialize model catalog
    let model_catalog = Arc::new(ModelCatalog::new().expect("Failed to initialize model catalog"));

    n!("catalog_init", "📚 Model catalog initialized ({} models)", model_catalog.len());

    // Initialize worker catalog
    let worker_catalog =
        Arc::new(WorkerCatalog::new().expect("Failed to initialize worker catalog"));

    n!("worker_cat_init", "🔧 Worker catalog initialized ({} binaries)", worker_catalog.len());

    // Initialize model provisioner
    let model_provisioner = Arc::new(
        ModelProvisioner::new().expect("Failed to initialize model provisioner")
    );
    n!("provisioner_init", "📥 Model provisioner initialized (HuggingFace)");

    // Create HiveInfo for heartbeat
    let hive_info = hive_contract::HiveInfo {
        id: hive_id.clone(),
        hostname: "127.0.0.1".to_string(),
        port,
        operational_status: hive_contract::OperationalStatus::Ready,
        health_status: hive_contract::HealthStatus::Healthy,
        version: env!("CARGO_PKG_VERSION").to_string(),
    };

    // Create PortAssigner for dynamic worker port allocation
    let port_assigner = port_assigner::PortAssigner::new();

    // Create shared HiveState for dynamic queen_url and heartbeat control
    let hive_state = Arc::new(HiveState {
        job_registry: job_registry.clone(),
        model_catalog: model_catalog.clone(),
        worker_catalog: worker_catalog.clone(),
        port_assigner, // Dynamic port allocation
        queen_url: Arc::new(RwLock::new(Some(queen_url.clone()))), // Dynamic queen URL
        heartbeat_running: Arc::new(AtomicBool::new(false)), // Heartbeat control
        hive_info: hive_info.clone(),
    });

    // Browser pairing and origin policy (see http/auth.rs)
    let auth_state = Arc::new(http::auth::AuthState::new(
        hive_id.clone(),
        http::auth::OriginPolicy::from_env(),
        http::auth::AuthState::default_store_path(),
    ));

    // Create broadcast channel for SSE heartbeat stream
    // Capacity of 100 events - if clients are slow, old events are dropped
    let (heartbeat_tx, _) = broadcast::channel::<http::heartbeat_stream::HiveHeartbeatEvent>(100);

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

    // Create HTTP state for job endpoints (for backwards compatibility)
    let job_state = http::jobs::HiveState {
        registry: job_registry,
        model_catalog,
        model_provisioner,
        worker_catalog,
        port_assigner: hive_state.port_assigner.clone(), // Share port assigner
    };

    // ============================================================
    // BUG FIX: | Fixed Axum routing panic on startup
    // ============================================================
    // SUSPICION:
    // - reported hive crashes immediately after spawn
    // - Error: "Path segments must not start with `:`. For capture groups, use `{capture}`"
    //
    // INVESTIGATION:
    // - Checked Axum version in Cargo.toml - using 0.7.x
    // - Found line 92 using old Axum 0.6 syntax `:job_id`
    // - Axum 0.7+ requires new syntax `{job_id}`
    //
    // ROOT CAUSE:
    // - Route pattern used old Axum 0.6 syntax (`:job_id`)
    // - Axum 0.7+ requires curly braces (`{job_id}`)
    // - This caused panic on router creation, before HTTP server started
    //
    // FIX:
    // - Changed `:job_id` to `{job_id}` in route pattern
    // - Now compatible with Axum 0.7+
    //
    // TESTING:
    // - ./rbee hive start - SUCCESS (no crash)
    // - pgrep -f rbee-hive - SUCCESS (process running)
    // - curl http://localhost:9000/health - SUCCESS (returns "ok")
    // ============================================================

    // Log debug mode status
    #[cfg(debug_assertions)]
    {
        eprintln!("🔧 [HIVE] Running in DEBUG mode");
        eprintln!("   - /dev/{{*path}} → Proxy to Vite dev server (port 7836)");
        eprintln!("   - / → Static files (if built)");
    }
    #[cfg(not(debug_assertions))]
    {
        eprintln!("🚀 [HIVE] Running in RELEASE mode");
        eprintln!("   - / → Embedded static files (production)");
    }

    // Create router with two different states
    // - HiveState for capabilities endpoint (needs queen_url)
    // - JobState for job endpoints (existing pattern)
    let mut app = Router::new()
        .route("/health", get(health_check))
        .route("/v1/capabilities", get(get_capabilities))
        .with_state(hive_state.clone()) // HiveState for capabilities
        // SSE heartbeat stream (for Queen and Hive SDK)
        .route("/v1/heartbeats/stream", get(http::handle_heartbeat_stream))
        .with_state(heartbeat_stream_state)
        .route("/v1/shutdown", post(http::handle_shutdown)) // Graceful shutdown endpoint
        .route("/v1/jobs", post(http::jobs::handle_create_job))
        .route("/v1/jobs/{job_id}/stream", get(http::jobs::handle_stream_job))
        .route("/v1/jobs/{job_id}", delete(http::jobs::handle_cancel_job))
        .with_state(job_state);

    // Browser pairing: POST /v1/pair trades the printed code for a bearer token
    let pair_router = Router::new()
        .route("/v1/pair", post(http::auth::handle_pair).delete(http::auth::handle_unpair))
        .route("/v1/pair/code", get(http::auth::handle_pair_code))
        .with_state(auth_state.clone());
    app = app.merge(pair_router);

    // Development proxy - Extract Vite dev server URL from queen_url
    // For remote hives, proxy to the dev machine (where queen is running)
    // CRITICAL: Axum requires {*path} syntax for wildcard capture, NOT *path
    // Using *path will panic: "Path segments must not start with `*`"
    // CRITICAL: Must be added BEFORE static router merge, otherwise static fallback catches it!
    // CRITICAL: Need both /dev and /dev/{*path} to handle root and subpaths
    
    // Extract hostname from queen_url (e.g., "http://localhost:7833" → "localhost")
    let vite_host = if let Ok(queen_uri) = queen_url.parse::<axum::http::Uri>() {
        queen_uri.host().unwrap_or("localhost").to_string()
    } else {
        "localhost".to_string()
    };
    let vite_url = format!("http://{}:7836", vite_host);
    
    n!("dev_proxy_config", "🔧 Dev proxy configured: /dev → {}", vite_url);
    
    let dev_proxy_state = http::DevProxyState {
        vite_url: std::sync::Arc::new(vite_url),
    };
    
    // Create dev proxy router with its own state
    let dev_router = Router::new()
        .route("/dev", get(http::dev_proxy_handler))
        .route("/dev/", get(http::dev_proxy_handler))
        .route("/dev/{*path}", get(http::dev_proxy_handler))
        .with_state(dev_proxy_state);
    
    // Merge dev router into main app
    app = app.merge(dev_router);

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
    // Tauri keeper, and rbee's UI dev servers in debug builds). It is the outermost layer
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

    app = app.layer(cors);

    // Loopback by default: the job API has no auth for non-browser callers.
    // A remote hive must opt in with RBEE_BIND_ADDR=0.0.0.0.
    let addr = env_config::bind_addr(port);

    // Narrate listen address
    n!("listen", "✅ Listening on http://{}", addr);

    let listener = tokio::net::TcpListener::bind(addr).await?;

    // Narrate ready state
    n!("ready", "✅ Hive ready");

    // One-time code for pairing a browser (rbee.stream) with this hive
    auth_state.announce_code();

    // Start heartbeat task with discovery (exponential backoff)
    // EDGE CASE #1 - Pass running_flag to prevent duplicate tasks
    // EDGE CASE #2 FIX - queen_url is optional (standalone mode)
    let _heartbeat_handle = heartbeat::start_heartbeat_task(
        hive_info.clone(),
        Some(queen_url.clone()),
        hive_state.heartbeat_running.clone(),
    );

    n!("heartbeat_start", "💓 Heartbeat task started (sending to {})", queen_url);

    axum::serve(listener, app).await?;

    Ok(())
}

/// Health check endpoint
/// Returns "ok" - used by hive start/stop/status operations
async fn health_check() -> &'static str {
    "ok"
}

/// Device information for capabilities response
#[derive(Debug, Serialize)]
struct HiveDevice {
    id: String,
    name: String,
    device_type: String,
    vram_gb: Option<u32>,
    compute_capability: Option<String>,
}

/// Capabilities response
#[derive(Debug, Serialize)]
struct CapabilitiesResponse {
    devices: Vec<HiveDevice>,
}

/// Query parameters for capabilities endpoint
#[derive(Debug, Deserialize)]
struct CapabilitiesQuery {
    /// Queen URL for bidirectional discovery
    queen_url: Option<String>,
}

/// Shared state for dynamic Queen URL and heartbeat control
#[derive(Clone)]
pub struct HiveState {
    pub job_registry: Arc<JobRegistry<String>>,
    pub model_catalog: Arc<ModelCatalog>,
    pub worker_catalog: Arc<WorkerCatalog>,
    pub port_assigner: port_assigner::PortAssigner, // Dynamic port allocation
    pub queen_url: Arc<RwLock<Option<String>>>, // Dynamic queen URL
    pub heartbeat_running: Arc<AtomicBool>, // Prevent duplicate tasks
    pub hive_info: hive_contract::HiveInfo, // For heartbeat
}

impl HiveState {
    /// Store queen URL dynamically
    /// EDGE CASE #2 - Validate URL before storing
    pub async fn set_queen_url(&self, url: String) -> Result<(), String> {
        // Validate URL
        if url.is_empty() {
            return Err("Cannot set empty queen_url".to_string());
        }
        
        if let Err(e) = url::Url::parse(&url) {
            return Err(format!("Invalid queen_url '{}': {}", url, e));
        }
        
        *self.queen_url.write().await = Some(url);
        Ok(())
    }
    
    /// Start heartbeat task (idempotent - only starts once)
    /// EDGE CASE #3 - Handle Queen URL changes
    /// EDGE CASE #2 FIX - queen_url is optional
    pub async fn start_heartbeat_task(&self, queen_url: Option<String>) {
        // Handle None case (standalone mode)
        let url = match queen_url {
            None => {
                n!("heartbeat_skip", "ℹ️  No queen_url provided, skipping heartbeat (standalone mode)");
                return;
            }
            Some(u) => u,
        };
        
        // EDGE CASE #3 - Check if URL changed
        let current_url = self.queen_url.read().await.clone();
        if let Some(existing) = current_url {
            if existing != url {
                n!("heartbeat_url_changed", "⚠️  Queen URL changed: {} → {}. Heartbeat will continue to old URL.", existing, url);
                // TODO: In future, implement graceful task restart for URL changes
                // For now, keep sending to original Queen (prevents thrashing)
            }
        }
        
        // Only start if not already running
        if self.heartbeat_running.swap(true, Ordering::SeqCst) {
            n!("heartbeat_skip", "💓 Heartbeat already running, skipping");
            return;
        }
        
        n!("heartbeat_start", "💓 Starting heartbeat task to {}", url);
        let hive_info = self.hive_info.clone();
        heartbeat::start_heartbeat_task(
            hive_info,
            Some(url),
            self.heartbeat_running.clone(),
        );
    }
}

/// Capabilities endpoint - returns detected GPU/CPU devices
async fn get_capabilities(
    Query(params): Query<CapabilitiesQuery>,
    State(state): State<Arc<HiveState>>,
) -> Json<CapabilitiesResponse> {
    // Narrate incoming request
    n!("caps_request", "📡 Received capabilities request from queen");
    
    // Handle queen_url parameter for discovery
    // EDGE CASE #2 - Validate queen_url before using
    if let Some(queen_url) = params.queen_url {
        n!("caps_queen_url", "🔗 Queen URL received: {}", queen_url);
        
        // Validate and store URL
        // Pass Some(url) for optional parameter
        match state.set_queen_url(queen_url.clone()).await {
            Ok(_) => {
                state.start_heartbeat_task(Some(queen_url)).await;
            }
            Err(e) => {
                n!("caps_invalid_url", "❌ Invalid queen_url rejected: {}", e);
            }
        }
    }

    // Narrate GPU detection attempt
    n!("caps_gpu_check", "🔍 Detecting GPUs via nvidia-smi...");

    // Detect GPUs
    let gpu_info = rbee_hive_device_detection::detect_gpus();

    // Narrate GPU detection results
    if gpu_info.count > 0 {
        n!("caps_gpu_found", "✅ Found {} GPU(s)", gpu_info.count);
    } else {
        n!("caps_gpu_none", "ℹ️  No GPUs detected, using CPU only");
    }

    let mut devices: Vec<HiveDevice> = gpu_info
        .devices
        .iter()
        .map(|gpu| HiveDevice {
            id: format!("GPU-{}", gpu.index),
            name: gpu.name.clone(),
            device_type: "gpu".to_string(),
            vram_gb: Some(gpu.vram_total_gb() as u32),
            compute_capability: Some(format!(
                "{}.{}",
                gpu.compute_capability.0, gpu.compute_capability.1
            )),
        })
        .collect();

    // Get actual CPU system information
    let cpu_cores = rbee_hive_device_detection::get_cpu_cores();
    let system_ram_gb = rbee_hive_device_detection::get_system_ram_gb();

    // Narrate CPU fallback
    n!("caps_cpu_add", "🖥️  Adding CPU-0: {} cores, {} GB RAM", cpu_cores, system_ram_gb);

    // Add CPU device (always available) with actual system info
    devices.push(HiveDevice {
        id: "CPU-0".to_string(),
        name: format!("CPU ({} cores)", cpu_cores),
        device_type: "cpu".to_string(),
        vram_gb: Some(system_ram_gb), // System RAM for CPU device
        compute_capability: None,
    });

    // Narrate response being sent
    n!("caps_response", "📤 Sending capabilities response ({} device(s))", devices.len());

    Json(CapabilitiesResponse { devices })
}

/// Settings that workers spawned by this hive inherit from its environment.
///
/// - Workers listen where the hive listens (`RBEE_BIND_ADDR`) unless
///   `RBEE_WORKER_BIND_ADDR` says otherwise, so a queen that can reach the hive can
///   also reach its workers.
/// - `RBEE_TOKEN` becomes the workers' API token (`LLORCH_API_TOKEN`).
///
/// Runs before anything else starts, so no other thread reads the environment yet.
fn configure_worker_env() {
    if std::env::var_os("RBEE_WORKER_BIND_ADDR").is_none() {
        if let Some(addr) = std::env::var_os("RBEE_BIND_ADDR") {
            std::env::set_var("RBEE_WORKER_BIND_ADDR", addr);
        }
    }
    if let Some(token) = env_config::shared_token() {
        std::env::set_var("LLORCH_API_TOKEN", token);
    }
}
