//! Tells the queen of this machine that this hive is ready

use anyhow::Result;
use rbee_contract::HiveReady;
use rbee_daemon::{local, Address, QUEEN};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Tell the queen that the hive `hive_id` answers at `hive_url`, trying again for 30 seconds. The queen then follows
/// the hive's telemetry.
pub(crate) async fn announce(hive_id: String, hive_url: String, state_dir: PathBuf) {
    let ready = HiveReady { hive_id, hive_url };
    for delay in [0, 2, 4, 8, 16] {
        tokio::time::sleep(Duration::from_secs(delay)).await;
        match tell_queen(&ready, &state_dir).await {
            Ok(()) => return tracing::info!("The queen knows this hive"),
            Err(error) => tracing::debug!("The queen was not told of this hive: {error:#}"),
        }
    }
    tracing::info!("No queen on this machine. Restart this hive once one runs, or list it in RBEE_HIVES of a queen");
}

async fn tell_queen(ready: &HiveReady, state_dir: &Path) -> Result<()> {
    let Address { url, token } = local(state_dir, &QUEEN)?;
    let client = reqwest::Client::builder().timeout(Duration::from_secs(5)).build()?;
    let mut request = client.post(format!("{url}/v1/hive/ready")).json(ready);
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    request.send().await?.error_for_status()?;
    Ok(())
}
