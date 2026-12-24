//! Queen subscribes to Hive SSE streams
//!
//! After discovery handshake, Queen connects to each hive's
//! GET /v1/heartbeats/stream and aggregates telemetry.

use anyhow::Result;
use futures::StreamExt;
use observability_narration_core::n;
use rbee_contract::{HealthStatus, HiveEvent, HiveInfo, OperationalStatus, QueenEvent};
use reqwest_eventsource::{Event, EventSource};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast;

/// Subscribe to a single hive's SSE stream
///
/// Queen calls this after receiving discovery callback.
/// Runs continuously, forwarding events to Queen's broadcast channel.
pub async fn subscribe_to_hive(
    hive_url: String,
    hive_id: String,
    hive_registry: Arc<queen_rbee_telemetry_registry::TelemetryRegistry>,
    queen_event_tx: broadcast::Sender<QueenEvent>,
) -> Result<()> {
    let stream_url = format!("{}/v1/heartbeats/stream", hive_url);
    
    n!("hive_subscribe_start", "📡 Subscribing to hive {} SSE stream: {}", hive_id, stream_url);
    
    loop {
        let mut request = reqwest::Client::new().get(&stream_url);
        if let Some(token) = env_config::shared_token() {
            request = request.bearer_auth(token);
        }
        let mut event_source = EventSource::new(request)?;
        
        // Register hive when connection opens
        let hive_info = HiveInfo {
            id: hive_id.clone(),
            hostname: hive_url.clone(),
            port: url::Url::parse(&hive_url).ok().and_then(|u| u.port_or_known_default()).unwrap_or(7835),
            operational_status: OperationalStatus::Ready,
            health_status: HealthStatus::Healthy,
            version: "0.1.0".to_string(),
        };
        hive_registry.register_hive(hive_info);
        n!("hive_connected", "✅ Hive {} connected and registered", hive_id);
        
        while let Some(event) = event_source.next().await {
            match event {
                Ok(Event::Message(msg)) => {
                    // Parse telemetry event
                    if let Ok(hive_event) = serde_json::from_str::<HiveEvent>(&msg.data) {
                        match hive_event {
                            // Record workers under the name the queen knows this hive by; a
                            // hive reports its own id ("localhost" by default) for itself.
                            HiveEvent::Telemetry { workers, timestamp, .. } => {
                                let hive_id = hive_id.clone();
                                tracing::trace!("Received telemetry from hive {}: {} workers", hive_id, workers.len());
                                
                                // Just store worker telemetry
                                // Hive is already registered when connection opened
                                hive_registry.update_workers(&hive_id, workers.clone());
                                
                                // Forward to Queen's SSE stream
                                let queen_event = QueenEvent::HiveTelemetry {
                                    hive_id,
                                    timestamp,
                                    workers,
                                };
                                
                                let _ = queen_event_tx.send(queen_event);
                            }
                        }
                    }
                }
                Ok(Event::Open) => {
                    n!("hive_subscribe_open", "🔗 SSE connection opened for hive {}", hive_id);
                }
                Err(e) => {
                    n!("hive_subscribe_error", "❌ Hive {} SSE error: {}", hive_id, e);
                    break;
                }
            }
        }
        
        hive_registry.remove_hive(&hive_id);
        n!("hive_disconnected", "🔌 Hive {} disconnected and removed", hive_id);
        
        // Retry connection after delay
        n!("hive_reconnect", "🔄 Reconnecting to hive {} in 5s...", hive_id);
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

/// Start subscription task for a hive
///
/// Spawns background task that runs forever.
/// Called when Queen receives discovery callback from hive.
pub fn start_hive_subscription(
    hive_url: String,
    hive_id: String,
    hive_registry: Arc<queen_rbee_telemetry_registry::TelemetryRegistry>,
    queen_event_tx: broadcast::Sender<QueenEvent>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        if let Err(e) = subscribe_to_hive(hive_url.clone(), hive_id.clone(), hive_registry, queen_event_tx).await {
            n!("hive_subscribe_fatal", "❌ Fatal error subscribing to hive {}: {}", hive_id, e);
        }
    })
}
