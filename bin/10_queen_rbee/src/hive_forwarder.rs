//! Finds the hive that a worker or model operation is for

use queen_rbee_telemetry_registry::TelemetryRegistry;
use rbee_contract::{ErrorCode, JobError};
use rbee_jobs::JobClient;

/// Client for the hive called `hive_id`; `NotFound` when no hive of that name is connected
pub fn hive_client(hive_id: &str, registry: &TelemetryRegistry, http: reqwest::Client) -> Result<JobClient, JobError> {
    Ok(JobClient {
        http,
        base_url: hive_url_for(hive_id, registry)?,
        token: env_config::shared_token(),
        name: format!("hive '{hive_id}'"),
        update: format!("rbee hive install {hive_id}"),
        version: env!("CARGO_PKG_VERSION"),
    })
}

/// URL of a hive: as registered (RBEE_HIVES or the hive's ready callback), or the
/// local hive's default URL for "localhost"
fn hive_url_for(hive_id: &str, hive_registry: &TelemetryRegistry) -> Result<String, JobError> {
    if let Some(hive) = hive_registry.get_hive(hive_id) {
        return Ok(hive.hostname);
    }
    if hive_id == "localhost" {
        return Ok(env_config::hive_url());
    }
    let known: Vec<String> = hive_registry.list_online_hives().into_iter().map(|h| h.id).collect();
    let message = format!(
        "Unknown hive '{}'. Connected hives: {}. Add remote hives with RBEE_HIVES=name=http://host:7835",
        hive_id,
        if known.is_empty() { "none".to_string() } else { known.join(", ") }
    );
    Err(JobError::new(ErrorCode::NotFound, message))
}
