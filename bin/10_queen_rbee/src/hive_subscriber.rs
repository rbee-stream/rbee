//! Follows the state stream of each hive

use crate::hive_forwarder::client_at;
use anyhow::{Context, Result};
use futures::{pin_mut, StreamExt};
use queen_rbee_telemetry_registry::TelemetryRegistry;
use rbee_daemon::{Address, Peers};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::task::JoinHandle;

/// Follow a hive's stream until it breaks. The hive counts as connected from its first snapshot.
async fn follow_hive(
    http: &reqwest::Client,
    hives: &Peers,
    hive_url: &str,
    hive_id: &str,
    hive_registry: &TelemetryRegistry,
) -> Result<()> {
    let address = Address { url: hive_url.to_string(), token: hives.token_for(hive_url) };
    let events = client_at(address, hive_id, http.clone()).events("/v1/state/stream").await?;
    pin_mut!(events);
    while let Some(event) = events.next().await {
        let snapshot = serde_json::from_str(&event?.data).context("the hive sent a state that is not one")?;
        if !hive_registry.is_online(hive_id) {
            tracing::info!("Hive {hive_id} is connected");
        }
        hive_registry.update_hive(hive_id, snapshot);
    }
    anyhow::bail!("the hive closed the stream")
}

/// Follows hives, each with one task that connects again when the stream breaks
#[derive(Clone)]
pub struct HiveSubscriber {
    http: reqwest::Client,
    hives: Peers,
    registry: Arc<TelemetryRegistry>,
    /// The task of each hive, by its name
    tasks: Arc<Mutex<HashMap<String, JoinHandle<()>>>>,
}

impl HiveSubscriber {
    pub fn new(http: reqwest::Client, hives: Peers, registry: Arc<TelemetryRegistry>) -> Self {
        Self { http, hives, registry, tasks: Arc::default() }
    }

    /// Follow the hive `name` at `url` from now on, and no longer at the address where it was before.
    pub fn follow(&self, name: String, url: String) {
        let Self { http, hives, registry, .. } = self.clone();
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        registry.follow_hive(&name, &url);
        let before = tasks.remove(&name);
        if let Some(before) = &before {
            before.abort();
        }
        let hive = name.clone();
        let task = tokio::spawn(async move {
            if let Some(before) = before {
                // It can still be at work until it has ended.
                let _ = before.await;
                registry.remove_hive(&hive);
            }
            loop {
                if let Err(error) = follow_hive(&http, &hives, &url, &hive, &registry).await {
                    tracing::warn!("Hive {hive} disconnected, trying again in 5 s: {error:#}");
                }
                registry.remove_hive(&hive);
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        });
        tasks.insert(name, task);
    }
}
