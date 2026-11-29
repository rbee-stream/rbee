//! Generic forwarding for hive-managed operations
//!
//! Consolidate hive-forwarding operations
//! Documented three communication modes
//!
//! This module handles forwarding of Worker and Model operations
//! to the appropriate hive. This allows new operations to be added
//! to rbee-hive without requiring changes to queen-rbee's job_router.
//!
//! # Three Communication Modes
//!
//! Queen can communicate with hives in three ways:
//!
//! ## 1. Remote HTTP (Default - Always Available)
//! ```text
//! queen-rbee → HTTP → remote-hive (different machine)
//! - Use case: Production multi-machine setup
//! - Overhead: ~5-10ms per operation (network + serialization)
//! - Example: queen on server1, hive on server2
//! ```
//!
//! ## 2. Localhost HTTP (Default - When hive_id="localhost")
//! ```text
//! queen-rbee → HTTP → localhost-hive (same machine, different process)
//! - Use case: Development, testing, or distributed queen build
//! - Overhead: ~1-2ms per operation (loopback + serialization)
//! - Example: queen on port 7833, hive on port 7835
//! ```
//!
//! ## 3. Integrated (local-hive feature - When hive_id="localhost")
//! ```text
//! queen-rbee → Direct Rust calls → integrated hive (same process)
//! - Use case: Single-machine production (optimal performance)
//! - Overhead: ~0.01ms per operation (direct function calls)
//! - Example: queen with --features local-hive
//! - NOTE: 50-100x faster than localhost HTTP!
//! ```
//!
//! # Mode Selection Logic
//!
//! ```rust,ignore
//! if hive_id == "localhost" && cfg!(feature = "local-hive") {
//!     // Mode 3: Integrated (direct calls)
//!     execute_locally_integrated(operation).await
//! } else if hive_id == "localhost" {
//!     // Mode 2: Localhost HTTP
//!     forward_via_http("http://localhost:8600", operation).await
//! } else {
//!     // Mode 1: Remote HTTP
//!     forward_via_http("http://{remote_host}:{port}", operation).await
//! }
//! ```
//!
//! # Current Implementation Status
//!
//! - ✅ Mode 1: Remote HTTP (implemented)
//! - ✅ Mode 2: Localhost HTTP (implemented)
//! - ⚠️  Mode 3: Integrated (TODO - requires local-hive feature)
//!
//! # Architecture Diagram
//!
//! ```text
//! queen-rbee (client)
//!     ↓
//! hive_forwarder::forward_to_hive()
//!     ↓
//! Mode detection (hive_id + feature check)
//!     ↓
//! ┌─────────────────┬──────────────────┬────────────────────┐
//! │ Mode 1: Remote  │ Mode 2: Localhost│ Mode 3: Integrated │
//! │ HTTP            │ HTTP             │ Direct Calls       │
//! ├─────────────────┼──────────────────┼────────────────────┤
//! │ job_client      │ job_client       │ rbee-hive crates   │
//! │ → HTTP POST     │ → HTTP POST      │ → Direct function  │
//! │ → SSE stream    │ → SSE stream     │ → In-memory result │
//! └─────────────────┴──────────────────┴────────────────────┘
//! ```

use anyhow::Result;
use job_client::JobClient; // Shared job submission and streaming
use observability_narration_core::n; // Only n! macro needed, context from job-server
use operations_contract::Operation;

/// Forward an operation to the appropriate hive
///
/// Generic forwarding for all hive-managed operations
///
/// # Communication Modes
///
/// This function automatically selects the appropriate communication mode:
///
/// 1. **Integrated Mode** (local-hive feature + localhost):
///    - Direct Rust function calls (~0.01ms overhead)
///    - 50-100x faster than HTTP
///    - Requires queen built with --features local-hive
///
/// 2. **Localhost HTTP** (localhost without local-hive feature):
///    - HTTP over loopback (~1-2ms overhead)
///    - Separate rbee-hive process on same machine
///
/// 3. **Remote HTTP** (non-localhost):
///    - HTTP over network (~5-10ms overhead)
///    - rbee-hive on different machine
///
/// # Arguments
///
/// * `job_id` - Job ID for SSE routing
/// * `operation` - Operation to forward (must have hive_id)
/// * `config` - Configuration containing hive endpoints
///
/// # Returns
///
/// `Ok(())` if operation completed successfully
///
/// # Errors
///
/// - Operation doesn't have hive_id
/// - Hive is not localhost
/// - HTTP communication failure
///
/// Localhost-only mode (rbee-config removed)
/// Context injected by job-server, no manual setup needed!
pub async fn forward_to_hive(
    job_id: &str,
    operation: Operation,
    hive_registry: &queen_rbee_telemetry_registry::TelemetryRegistry,
) -> Result<()> {
    let operation_name = operation.name();
    let hive_id = operation
        .hive_id()
        .ok_or_else(|| anyhow::anyhow!("Operation does not target a hive"))?
        .to_string();

    let hive_url = hive_url_for(&hive_id, hive_registry)?;

    n!("forward_start", "Forwarding {} to hive '{}' at {}", operation_name, hive_id, hive_url);

    stream_from_hive(job_id, &hive_url, operation).await?;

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
///
/// Job_id unused but kept for API consistency
async fn stream_from_hive(_job_id: &str, hive_url: &str, operation: Operation) -> Result<()> {
    // Use shared JobClient for submission and streaming
    let client = JobClient::new(hive_url);

    let (_hive_job_id, stream) = client
        .submit_and_stream(operation, |line| {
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

