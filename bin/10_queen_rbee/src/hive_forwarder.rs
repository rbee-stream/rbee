//! Forwards worker and model operations to the hive that they name, over HTTP.
//!
//! New hive operations need no change in queen-rbee's job_router.

use anyhow::Result;
use job_client::JobClient; // Shared job submission and streaming
use observability_narration_core::n; // Only n! macro needed, context from job-server
use rbee_contract::{HiveOperation, QueenRequest};

/// Forward an operation to the appropriate hive
///
/// Generic forwarding for all hive-managed operations
///
/// # Arguments
///
/// * `hive_id` - Hive to forward to
/// * `operation` - Operation to forward
/// * `hive_registry` - Knows where each hive is
///
/// # Returns
///
/// `Ok(())` if operation completed successfully
///
/// # Errors
///
/// - No hive of that name is connected
/// - HTTP communication failure
///
/// Context injected by job-server, no manual setup needed!
pub async fn forward_to_hive(
    hive_id: String,
    operation: HiveOperation,
    hive_registry: &queen_rbee_telemetry_registry::TelemetryRegistry,
) -> Result<()> {
    let hive_url = hive_url_for(&hive_id, hive_registry)?;

    n!("forward_start", "Forwarding to hive '{}' at {}", hive_id, hive_url);

    // A 0.1.x hive refuses an operation without hive_id.
    let request = QueenRequest::Hive { hive_id: hive_id.clone(), operation };
    stream_from_hive(&hive_url, &request).await?;

    n!("forward_complete", "Operation completed on hive '{}'", hive_id);

    Ok(())
}

/// URL of a hive: as registered (RBEE_HIVES or the hive's ready callback), or the
/// local hive's default URL for "localhost"
fn hive_url_for(
    hive_id: &str,
    hive_registry: &queen_rbee_telemetry_registry::TelemetryRegistry,
) -> Result<String> {
    if let Some(hive) = hive_registry.get_hive(hive_id) {
        return Ok(hive.hostname.trim_end_matches('/').to_string());
    }
    if hive_id == "localhost" {
        return Ok(env_config::hive_url());
    }
    let known: Vec<String> = hive_registry.list_online_hives().into_iter().map(|h| h.id).collect();
    anyhow::bail!(
        "Unknown hive '{}'. Connected hives: {}. Add remote hives with RBEE_HIVES=name=http://host:7835",
        hive_id,
        if known.is_empty() { "none".to_string() } else { known.join(", ") }
    )
}

/// Stream responses from hive back to client
async fn stream_from_hive(hive_url: &str, request: &QueenRequest) -> Result<()> {
    // Use shared JobClient for submission and streaming
    let client = JobClient::new(hive_url);

    let (_hive_job_id, stream) = client
        .submit_and_stream(request, |line| {
            // Completion markers are handled by JobClient; forward everything else.
            if line != "[DONE]" && line != "[CANCELLED]" && !line.starts_with("[ERROR]") {
                n!("forward_data", "{}", line);
            }
            Ok(())
        })
        .await?;

    // The hive only runs the job once its stream is read, so this must be awaited.
    stream.await?;

    Ok(())
}

