//! Queen subscribes to Hive SSE streams
//!
//! After discovery handshake, Queen connects to each hive's
//! GET /v1/heartbeats/stream and aggregates telemetry.

use anyhow::{Context, Result};
use futures::{pin_mut, StreamExt};
use queen_rbee_telemetry_registry::TelemetryRegistry;
use rbee_contract::{HealthStatus, HiveEvent, HiveInfo, OperationalStatus, QueenEvent};
use rbee_daemon::Peers;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast;

/// Follow a hive's stream until it breaks. The hive is registered when the stream is open.
///
/// The protocol version is not checked: the telemetry of a 0.1.x hive reads the same.
async fn follow_hive(
    http: &reqwest::Client,
    hives: &Peers,
    hive_url: &str,
    hive_id: &str,
    hive_registry: &TelemetryRegistry,
    queen_event_tx: &broadcast::Sender<QueenEvent>,
) -> Result<()> {
    let mut request = http.get(format!("{}/v1/heartbeats/stream", hive_url));
    if let Some(token) = hives.token_for(hive_url) {
        request = request.bearer_auth(token);
    }
    let answer = tokio::time::timeout(Duration::from_secs(15), request.send()).await.context("no answer in 15 s")??;
    let events = rbee_jobs::sse_events(answer.error_for_status()?);
    pin_mut!(events);

    hive_registry.register_hive(HiveInfo {
        id: hive_id.to_string(),
        hostname: hive_url.to_string(),
        port: url::Url::parse(hive_url).ok().and_then(|u| u.port_or_known_default()).unwrap_or(7835),
        operational_status: OperationalStatus::Ready,
        health_status: HealthStatus::Healthy,
        version: "0.1.0".to_string(),
    });
    tracing::info!("✅ Hive {} connected and registered", hive_id);

    while let Some(event) = events.next().await {
        // Record workers under the name the queen knows this hive by; a
        // hive reports its own id ("localhost" by default) for itself.
        if let Ok(HiveEvent::Telemetry { workers, timestamp, .. }) = serde_json::from_str(&event?.data) {
            hive_registry.update_workers(hive_id, workers.clone());
            let _ = queen_event_tx.send(QueenEvent::HiveTelemetry { hive_id: hive_id.to_string(), timestamp, workers });
        }
    }
    anyhow::bail!("the hive closed the stream")
}

/// Start subscription task for a hive
///
/// Spawns background task that runs forever and connects again when the stream breaks.
/// Called when Queen receives discovery callback from hive.
pub fn start_hive_subscription(
    http: reqwest::Client,
    hives: Peers,
    hive_url: String,
    hive_id: String,
    hive_registry: Arc<TelemetryRegistry>,
    queen_event_tx: broadcast::Sender<QueenEvent>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            tracing::info!("📡 Subscribing to hive {} at {}", hive_id, hive_url);
            if let Err(error) = follow_hive(&http, &hives, &hive_url, &hive_id, &hive_registry, &queen_event_tx).await {
                tracing::warn!("🔌 Hive {} disconnected, trying again in 5s: {:#}", hive_id, error);
            }
            hive_registry.remove_hive(&hive_id);
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    })
}
