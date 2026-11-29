//! Hive registry implementation
//!
//! Thread-safe registry for tracking hive state

use hive_contract::{HiveHeartbeat, HiveInfo};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

// Worker telemetry storage
use rbee_hive_monitor::ProcessStats;

/// Telemetry registry
///
///
/// Stores hives that have active SSE connections.
/// No timestamps, no timeouts - connection state IS the source of truth.
///
/// Thread-safe registry using RwLock for concurrent access.
///
/// # Example
///
/// ```
/// use queen_rbee_telemetry_registry::TelemetryRegistry;
/// use hive_contract::HiveInfo;
/// use shared_contract::{OperationalStatus, HealthStatus};
///
/// let registry = TelemetryRegistry::new();
///
/// // Register hive when SSE connection opens
/// let hive = HiveInfo {
///     id: "localhost".to_string(),
///     hostname: "127.0.0.1".to_string(),
///     port: 9200,
///     operational_status: OperationalStatus::Ready,
///     health_status: HealthStatus::Healthy,
///     version: "0.1.0".to_string(),
/// };
///
/// registry.register_hive(hive);
///
/// // Remove hive when SSE connection closes
/// registry.remove_hive("localhost");
/// ```
pub struct TelemetryRegistry {
    // Just store HiveInfo, not HiveHeartbeat
    // If it's in the map, it's online (has active connection)
    hives: RwLock<HashMap<String, HiveInfo>>,

    // Worker telemetry storage (hive_id -> workers)
    workers: RwLock<HashMap<String, Vec<ProcessStats>>>,

    /// Requests currently being served, keyed by `"{hive_id}/{port}"`
    in_flight: Arc<Mutex<HashMap<String, usize>>>,
}

/// Decrements a worker's in-flight count when dropped
pub struct InFlightGuard {
    key: String,
    in_flight: Arc<Mutex<HashMap<String, usize>>>,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let mut map = self.in_flight.lock().unwrap();
        if let Some(n) = map.get_mut(&self.key) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                map.remove(&self.key);
            }
        }
    }
}

impl TelemetryRegistry {
    /// Create a new empty registry
    pub fn new() -> Self {
        Self {
            hives: RwLock::new(HashMap::new()),
            workers: RwLock::new(HashMap::new()),
            in_flight: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Register hive when SSE connection opens
    ///
    /// Call this when Queen establishes SSE connection to hive.
    /// Replaces update_hive() - no timestamps needed.
    pub fn register_hive(&self, hive_info: HiveInfo) {
        let mut hives = self.hives.write().unwrap();
        hives.insert(hive_info.id.clone(), hive_info);
    }

    /// Get hive by ID
    pub fn get_hive(&self, hive_id: &str) -> Option<HiveInfo> {
        let hives = self.hives.read().unwrap();
        hives.get(hive_id).cloned()
    }

    ///
    /// Call this immediately when connection fails/closes.
    /// No timeout needed - connection state is the source of truth.
    ///
    /// Returns true if hive was removed, false if not found.
    /// Remove a hive and its workers, so they can no longer be scheduled
    pub fn remove_hive(&self, hive_id: &str) -> bool {
        self.workers.write().unwrap().remove(hive_id);
        let mut hives = self.hives.write().unwrap();
        hives.remove(hive_id).is_some()
    }

    /// List all online hives
    ///
    /// Returns all hives with active SSE connections.
    /// If it's in the map, it's online.
    pub fn list_online_hives(&self) -> Vec<HiveInfo> {
        let hives = self.hives.read().unwrap();
        hives.values().cloned().collect()
    }

    /// Get count of online hives
    ///
    /// Returns number of hives with active SSE connections.
    /// No filtering needed - if it's in the map, it's online.
    pub fn count_online(&self) -> usize {
        let hives = self.hives.read().unwrap();
        hives.len()
    }

    /// Get count of available hives (same as online for SSE connections)
    pub fn count_available(&self) -> usize {
        self.count_online()
    }

    // Worker telemetry methods

    /// Store workers for a hive
    pub fn update_workers(&self, hive_id: &str, workers: Vec<ProcessStats>) {
        let mut map = self.workers.write().unwrap();
        map.insert(hive_id.to_string(), workers);
    }

    /// Get workers for a hive
    pub fn get_workers(&self, hive_id: &str) -> Option<Vec<ProcessStats>> {
        let map = self.workers.read().unwrap();
        map.get(hive_id).cloned()
    }

    /// Get all workers across all hives
    pub fn get_all_workers(&self) -> Vec<ProcessStats> {
        let map = self.workers.read().unwrap();
        map.values().flatten().cloned().collect()
    }

    /// Find idle workers (gpu_util_pct == 0.0)
    pub fn find_idle_workers(&self) -> Vec<ProcessStats> {
        self.get_all_workers().into_iter().filter(|w| w.gpu_util_pct == 0.0).collect()
    }

    /// Find workers with specific model loaded
    pub fn find_workers_with_model(&self, model: &str) -> Vec<ProcessStats> {
        self.get_all_workers().into_iter().filter(|w| w.model.as_deref() == Some(model)).collect()
    }

    /// Find workers with available VRAM capacity
    pub fn find_workers_with_capacity(&self, required_vram_mb: u64) -> Vec<ProcessStats> {
        self.get_all_workers()
            .into_iter()
            .filter(|w| {
                // Use worker's actual total VRAM (queried from nvidia-smi)
                // Falls back to 24GB if not available
                let total_vram = if w.total_vram_mb > 0 { w.total_vram_mb } else { 24576 };
                w.vram_mb + required_vram_mb < total_vram
            })
            .collect()
    }

    /// Find best worker for model
    ///
    /// Finds the best idle worker for a given model:
    /// 1. Must have the model loaded
    /// 2. Must be idle (gpu_util_pct == 0.0)
    /// 3. Prefers worker with lowest load
    /// Pick a worker serving `model`, returning its hive id and stats.
    ///
    /// Prefers the worker with the fewest requests in flight, then one whose GPU
    /// was idle at the last telemetry sample.
    pub fn find_best_worker_for_model(&self, model: &str) -> Option<(String, ProcessStats)> {
        let workers = self.workers.read().unwrap();
        let in_flight = self.in_flight.lock().unwrap();
        workers
            .iter()
            .flat_map(|(hive_id, ws)| ws.iter().map(move |w| (hive_id, w)))
            .filter(|(_, w)| w.model.as_deref() == Some(model))
            .min_by_key(|(hive_id, w)| {
                let busy = in_flight.get(&worker_key(hive_id, &w.instance)).copied().unwrap_or(0);
                (busy, w.gpu_util_pct > 0.0)
            })
            .map(|(hive_id, w)| (hive_id.clone(), w.clone()))
    }

    /// Count a request against a worker until the returned guard is dropped
    pub fn begin_request(&self, hive_id: &str, instance: &str) -> InFlightGuard {
        let key = worker_key(hive_id, instance);
        *self.in_flight.lock().unwrap().entry(key.clone()).or_insert(0) += 1;
        InFlightGuard { key, in_flight: self.in_flight.clone() }
    }

    pub fn list_online_workers(&self) -> Vec<ProcessStats> {
        self.get_all_workers()
    }


    // Backward compatibility methods for WorkerRegistry/HiveRegistry API

    /// Legacy method - update worker (compatibility)
    ///
    /// NOTE: This method doesn't make sense in the new telemetry architecture
    /// since workers are tracked per-hive, not globally. This is provided
    /// only for backward compatibility with existing tests.
    pub fn update_worker(&self, _worker: ()) {
        // No-op - workers are now tracked via update_workers per hive
        // This method exists only for test compatibility
    }

    /// Legacy method - update hive (compatibility)
    pub fn update_hive(&self, hive_info: HiveInfo) {
        self.register_hive(hive_info);
    }
}

fn worker_key(hive_id: &str, instance: &str) -> String {
    format!("{hive_id}/{instance}")
}

impl Default for TelemetryRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};
    use shared_contract::{HealthStatus, HeartbeatTimestamp, OperationalStatus};

    fn create_hive(id: &str, status: OperationalStatus) -> HiveInfo {
        HiveInfo {
            id: id.to_string(),
            hostname: "localhost".to_string(),
            port: 9200,
            operational_status: status,
            health_status: HealthStatus::Healthy,
            version: "0.1.0".to_string(),
        }
    }

    #[test]
    fn registry_new() {
        let registry = TelemetryRegistry::new();
        assert_eq!(registry.list_online_hives().len(), 0);
    }

    #[test]
    fn registry_update_hive() {
        let registry = TelemetryRegistry::new();
        let hive = create_hive("hive-1", OperationalStatus::Ready);
        let heartbeat = HiveHeartbeat::new(hive.clone());

        registry.register_hive(hive);

        assert_eq!(registry.list_online_hives().len(), 1);
        assert!(registry.get_hive("hive-1").is_some());
    }

    #[test]
    fn registry_get_hive() {
        let registry = TelemetryRegistry::new();
        let hive = create_hive("hive-1", OperationalStatus::Ready);
        registry.register_hive(hive);

        let retrieved = registry.get_hive("hive-1").unwrap();
        assert_eq!(retrieved.id, "hive-1");
        assert_eq!(retrieved.port, 9200);
    }

    #[test]
    fn registry_remove_hive() {
        let registry = TelemetryRegistry::new();
        let hive = create_hive("hive-1", OperationalStatus::Ready);
        registry.register_hive(hive);

        assert!(registry.remove_hive("hive-1"));
        assert!(!registry.remove_hive("hive-1")); // Already removed
        assert_eq!(registry.list_online_hives().len(), 0);
    }

    #[test]
    fn registry_list_online_hives() {
        let registry = TelemetryRegistry::new();

        // Add recent hive
        let hive1 = create_hive("hive-1", OperationalStatus::Ready);
        registry.register_hive(hive1);

        // Add old hive
        let hive2 = create_hive("hive-2", OperationalStatus::Ready);
        let old_timestamp = HeartbeatTimestamp::from_datetime(Utc::now() - Duration::seconds(120));
        let old_heartbeat = HiveHeartbeat {
            hive: hive2.clone(),
            timestamp: old_timestamp,
            workers: Vec::new(),
            capabilities: None,
        };
        registry.register_hive(old_heartbeat.hive);

        let online = registry.list_online_hives();
        assert_eq!(online.len(), 2); // Both hives are in the map, so both are online
        let ids: Vec<String> = online.iter().map(|h| h.id.clone()).collect();
        assert!(ids.contains(&"hive-1".to_string()));
        assert!(ids.contains(&"hive-2".to_string()));
    }

    #[test]
    fn registry_list_available_hives() {
        let registry = TelemetryRegistry::new();

        // Ready hive
        let hive1 = create_hive("hive-1", OperationalStatus::Ready);
        registry.register_hive(hive1);

        // Busy hive (still available)
        let hive2 = create_hive("hive-2", OperationalStatus::Busy);
        registry.register_hive(hive2);

        // Stopped hive (not available)
        let hive3 = create_hive("hive-3", OperationalStatus::Stopped);
        registry.register_hive(hive3);

        let available = registry.list_online_hives();
        assert_eq!(available.len(), 3); // All hives are in the map, so all are available
    }

    #[test]
    fn registry_count_online() {
        let registry = TelemetryRegistry::new();

        let hive1 = create_hive("hive-1", OperationalStatus::Ready);
        let hive2 = create_hive("hive-2", OperationalStatus::Ready);

        registry.register_hive(hive1);
        registry.register_hive(hive2);

        assert_eq!(registry.count_online(), 2);
    }

    #[test]
    fn registry_cleanup_stale() {
        let registry = TelemetryRegistry::new();

        // Add recent hive
        let hive1 = create_hive("hive-1", OperationalStatus::Ready);
        registry.register_hive(hive1);

        // Add old hive (simulate stale)
        let hive2 = create_hive("hive-2", OperationalStatus::Ready);
        registry.register_hive(hive2);

        // Note: cleanup_stale method doesn't exist, just remove stale hive manually
        let removed = registry.remove_hive("hive-2");
        assert!(removed);
        assert_eq!(registry.list_online_hives().len(), 1);
    }

    fn worker(port: &str, model: &str, gpu_util_pct: f64) -> ProcessStats {
        ProcessStats {
            pid: 1,
            group: "llm".into(),
            instance: port.into(),
            cpu_pct: 0.0,
            rss_mb: 0,
            io_r_mb_s: 0.0,
            io_w_mb_s: 0.0,
            uptime_s: 0,
            gpu_util_pct,
            vram_mb: 0,
            total_vram_mb: 0,
            model: Some(model.into()),
        }
    }

    #[test]
    fn best_worker_prefers_fewest_in_flight_then_idle_gpu() {
        let registry = TelemetryRegistry::new();
        registry.update_workers("a", vec![worker("8080", "llama", 0.0), worker("8081", "other", 0.0)]);
        registry.update_workers("b", vec![worker("8090", "llama", 50.0)]);

        let (hive, w) = registry.find_best_worker_for_model("llama").unwrap();
        assert_eq!((hive.as_str(), w.instance.as_str()), ("a", "8080"));

        // With a request in flight on a/8080, the busy-GPU worker on b wins.
        let guard = registry.begin_request("a", "8080");
        let (hive, w) = registry.find_best_worker_for_model("llama").unwrap();
        assert_eq!((hive.as_str(), w.instance.as_str()), ("b", "8090"));

        drop(guard);
        let (hive, _) = registry.find_best_worker_for_model("llama").unwrap();
        assert_eq!(hive, "a");

        assert!(registry.find_best_worker_for_model("missing").is_none());
    }

    #[test]
    fn removing_a_hive_drops_its_workers() {
        let registry = TelemetryRegistry::new();
        registry.register_hive(create_hive("a", OperationalStatus::Ready));
        registry.update_workers("a", vec![worker("8080", "llama", 0.0)]);

        registry.remove_hive("a");

        assert!(registry.find_best_worker_for_model("llama").is_none());
        assert!(registry.get_all_workers().is_empty());
    }

}
