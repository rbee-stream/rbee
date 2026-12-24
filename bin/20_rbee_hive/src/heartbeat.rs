//! Tells the queen that this hive is ready

use anyhow::Result;
use hive_contract::HiveInfo;
use observability_narration_core::n; // Narration for discovery

// Old POST-based continuous telemetry is deprecated.
// Hive now broadcasts via SSE GET /v1/heartbeats/stream

/// Send ready callback to queen (one-time discovery)
///
/// Replaces send_heartbeat_to_queen() for discovery.
/// This is a ONE-TIME callback that tells Queen "I'm ready, subscribe to my SSE stream".
/// After this, Queen subscribes to GET /v1/heartbeats/stream for continuous telemetry.
async fn send_ready_callback_to_queen(
    hive_info: &HiveInfo,
    queen_url: &str,
) -> Result<()> {
    tracing::debug!("Sending ready callback to queen at {}", queen_url);

    #[derive(serde::Serialize)]
    struct HiveReadyCallback {
        hive_id: String,
        hive_url: String,
    }

    let callback = HiveReadyCallback {
        hive_id: hive_info.id.clone(),
        hive_url: format!("http://{}:{}", hive_info.hostname, hive_info.port),
    };

    // 5-second timeout
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()?;
    
    let response = client
        .post(format!("{}/v1/hive/ready", queen_url))
        .json(&callback)
        .send()
        .await?;

    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_else(|_| "unknown error".to_string());
        anyhow::bail!("Ready callback failed with status {}: {}", status, body);
    }

    tracing::debug!("Ready callback sent successfully");
    Ok(())
}

/// Start heartbeat task with discovery phase
///
/// Implements exponential backoff discovery
/// An empty queen_url means the hive runs standalone
pub fn start_heartbeat_task(
    hive_info: HiveInfo,
    queen_url: String,
) -> tokio::task::JoinHandle<()> {
    if queen_url.is_empty() {
        n!("heartbeat_disabled", "ℹ️  Empty queen_url, heartbeat disabled (standalone mode)");
        return tokio::spawn(async {});
    }
    if let Err(e) = url::Url::parse(&queen_url) {
        n!("heartbeat_invalid_url", "❌ Invalid queen_url '{}': {}. Heartbeat disabled.", queen_url, e);
        return tokio::spawn(async {});
    }

    tokio::spawn(start_discovery_with_backoff(hive_info, queen_url))
}

/// Discovery phase with exponential backoff
///
/// - 5 attempts with exponential backoff: 0s, 2s, 4s, 8s, 16s
/// - On first 200 OK: transition to normal telemetry
/// - After 5 failures: stop; the queen can still connect to a hive listed in its RBEE_HIVES
async fn start_discovery_with_backoff(hive_info: HiveInfo, queen_url: String) {
    let delays = [0, 2, 4, 8, 16]; // Exponential backoff in seconds
    
    n!("discovery_start", "🔍 Starting discovery with exponential backoff");
    
    for (attempt, delay) in delays.iter().enumerate() {
        if *delay > 0 {
            tokio::time::sleep(tokio::time::Duration::from_secs(*delay)).await;
        }
        
        n!("discovery_attempt", "🔍 Discovery attempt {} (delay: {}s)", attempt + 1, delay);
        
        // Send ready callback (one-time, no capabilities needed)
        // Queen will subscribe to our SSE stream after receiving this
        match send_ready_callback_to_queen(&hive_info, &queen_url).await {
            Ok(_) => {
                n!("discovery_success", "✅ Discovery successful! Queen will subscribe to our SSE stream");
                // No telemetry task needed - SSE broadcaster handles it
                return;
            }
            Err(e) => {
                n!("discovery_failed", "❌ Discovery attempt {} failed: {}", attempt + 1, e);
            }
        }
    }
    
    // All 5 attempts failed
    n!("discovery_stopped", "⏸️  All discovery attempts failed. Restart this hive once the queen runs, or list it in the queen's RBEE_HIVES");
}

// Old POST-based continuous telemetry (1s interval) is deprecated.
// Hive now broadcasts telemetry via SSE stream (heartbeat_stream.rs)
// Worker telemetry collection implemented in rbee-hive-monitor crate
