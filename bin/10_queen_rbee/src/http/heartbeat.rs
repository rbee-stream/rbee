//! Heartbeat HTTP endpoints
//!
//! Hive telemetry with worker details

use axum::{extract::State, http::StatusCode, Json};
use queen_rbee_telemetry_registry::TelemetryRegistry; // Telemetry registry
use rbee_contract::{HiveReady, QueenEvent};
use serde::Serialize;
use std::sync::Arc;
use tokio::sync::broadcast; // Broadcast channel for real-time events

/// State for the heartbeat endpoint
///
/// WorkerRegistry populated from Hive telemetry
#[derive(Clone)]
pub struct HeartbeatState {
    /// Worker registry (populated from Hive telemetry)
    pub worker_registry: Arc<TelemetryRegistry>,

    /// Hive registry (stores hive info + workers)
    pub hive_registry: Arc<TelemetryRegistry>,

    /// Broadcast channel for real-time events
    pub event_tx: broadcast::Sender<QueenEvent>,

    /// Client for the hives
    pub http: reqwest::Client,
}

/// HTTP response for heartbeat acknowledgement
#[derive(Serialize)]
pub struct HttpHeartbeatAcknowledgement {
    /// Status of the heartbeat processing (e.g., "ok", "error")
    pub status: String,
    /// Human-readable message about the heartbeat result
    pub message: String,
}

// Old POST-based continuous telemetry receiver is deprecated.
// Queen now subscribes to hive SSE streams (hive_subscriber.rs)

/// POST /v1/hive/ready - Discovery callback from hive
///
/// When hive sends this, Queen subscribes to its SSE stream.
///
/// Discovery flow:
/// 1. Hive detects Queen (via GET /capabilities or startup)
/// 2. Hive sends POST /v1/hive/ready (one-time callback)
/// 3. Queen subscribes to GET /v1/heartbeats/stream on hive
/// 4. Continuous telemetry flows via SSE
pub async fn handle_hive_ready(
    State(state): State<HeartbeatState>,
    Json(callback): Json<HiveReady>,
) -> Result<Json<HttpHeartbeatAcknowledgement>, (StatusCode, String)> {
    eprintln!(
        "🐝 Hive ready callback: hive_id={}, url={}",
        callback.hive_id, callback.hive_url
    );
    
    // Store initial hive info (register URL)
    // Note: HiveRegistry doesn't have register_hive_url yet, will be added
    // For now, the SSE subscription will populate the registry
    
    // Start SSE subscription to this hive
    let _subscription_handle = crate::hive_subscriber::start_hive_subscription(
        state.http.clone(),
        callback.hive_url.clone(),
        callback.hive_id.clone(),
        state.hive_registry.clone(),
        state.event_tx.clone(),
    );
    
    tracing::info!("✅ Hive {} ready, subscription started", callback.hive_id);
    
    Ok(Json(HttpHeartbeatAcknowledgement {
        status: "ok".to_string(),
        message: format!("Subscribed to hive {} SSE stream", callback.hive_id),
    }))
}
