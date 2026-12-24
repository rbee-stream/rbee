//! Finds the hive that a worker or model operation is for

use queen_rbee_telemetry_registry::TelemetryRegistry;
use rbee_contract::{ErrorCode, JobError};
use rbee_daemon::{Address, Peers};
use rbee_jobs::JobClient;

/// Client for the hive called `hive_id`; `NotFound` when the queen knows no hive of that name
pub(crate) fn hive_client(
    hive_id: &str,
    registry: &TelemetryRegistry,
    hives: &Peers,
    http: reqwest::Client,
) -> Result<JobClient, JobError> {
    Ok(client_at(hive_address(hive_id, registry, hives)?, hive_id, http))
}

/// Client for the hive called `hive_id` at this address
pub(crate) fn client_at(Address { url, token }: Address, hive_id: &str, http: reqwest::Client) -> JobClient {
    JobClient {
        http,
        base_url: url,
        token,
        name: format!("hive '{hive_id}'"),
        update: format!("rbee hive install {hive_id}"),
        version: crate::VERSION,
    }
}

/// A hive as registered (RBEE_HIVES or the hive's ready callback), or the hive of this machine for "localhost"
fn hive_address(hive_id: &str, registry: &TelemetryRegistry, hives: &Peers) -> Result<Address, JobError> {
    if let Some(hive) = registry.get_hive(hive_id) {
        return Ok(Address { token: hives.token_for(&hive.hostname), url: hive.hostname });
    }
    if hive_id == "localhost" {
        return hives.local().map_err(|error| JobError::new(ErrorCode::Unavailable, format!("{error:#}")));
    }
    // Not connected: the request to it tells why, for instance that it is of another version.
    if let Some(url) = registry.followed_url(hive_id) {
        return Ok(Address { token: hives.token_for(&url), url });
    }
    let known = registry.followed_hives();
    let message = format!(
        "Unknown hive '{}'. Known hives: {}. Add remote hives with RBEE_HIVES=name=http://host:7835",
        hive_id,
        if known.is_empty() { "none".to_string() } else { known.join(", ") }
    );
    Err(JobError::new(ErrorCode::NotFound, message))
}
