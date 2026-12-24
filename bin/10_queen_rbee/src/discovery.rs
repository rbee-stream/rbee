//! Connect to the remote hives listed in `RBEE_HIVES`.
//!
//! The queen subscribes to each hive's telemetry stream itself, so a hive never needs
//! to reach back to the queen. The local hive still announces itself through
//! `POST /v1/hive/ready`.

use std::sync::Arc;
use tokio::sync::broadcast;

/// Start a telemetry subscription for every hive in `RBEE_HIVES`.
/// Each subscription reconnects on its own if the hive goes away.
pub fn connect_configured_hives(
    http: reqwest::Client,
    hive_registry: Arc<queen_rbee_telemetry_registry::TelemetryRegistry>,
    event_tx: broadcast::Sender<rbee_contract::QueenEvent>,
) {
    let hives = env_config::configured_hives();
    if hives.is_empty() {
        return;
    }
    if env_config::shared_token().is_none() {
        tracing::warn!("⚠️  RBEE_HIVES is set but RBEE_TOKEN is not; remote hives and workers will reject requests if they require a token");
    }
    for (name, url) in hives {
        tracing::info!("🔗 Connecting to hive '{}' at {}", name, url);
        queen_rbee::hive_subscriber::start_hive_subscription(http.clone(), url, name, hive_registry.clone(), event_tx.clone());
    }
}
