//! What the queen knows of the hives that it follows

use rbee_contract::{resolve, HiveSnapshot, NoSingleModel, WorkerInfo, WorkerState};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::watch;

/// The hives that the queen follows, and the last snapshot of each one that is connected
#[derive(Default)]
pub struct TelemetryRegistry {
    /// URL of each hive that the queen follows, also while it is not connected
    followed: RwLock<HashMap<String, String>>,
    online: watch::Sender<BTreeMap<String, HiveSnapshot>>,
    /// Requests of this queen that a worker serves now, by hive and worker. A hive tells its count only later.
    in_flight: Arc<Mutex<HashMap<(String, String), u32>>>,
}

/// Decrements a worker's in-flight count when dropped
pub struct InFlightGuard {
    key: (String, String),
    in_flight: Arc<Mutex<HashMap<(String, String), u32>>>,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let mut map = self.in_flight.lock().unwrap();
        if let Some(n) = map.get_mut(&self.key) {
            *n -= 1;
            if *n == 0 {
                map.remove(&self.key);
            }
        }
    }
}

impl TelemetryRegistry {
    /// Create a new empty registry
    pub fn new() -> Self {
        Self::default()
    }

    /// Remember where a hive is, before it is connected
    pub fn follow_hive(&self, hive_id: &str, url: &str) {
        self.followed.write().unwrap().insert(hive_id.to_string(), url.to_string());
    }

    /// URL of a hive that the queen follows, connected or not
    pub fn followed_url(&self, hive_id: &str) -> Option<String> {
        self.followed.read().unwrap().get(hive_id).cloned()
    }

    /// Names of the hives that the queen follows, sorted
    pub fn followed_hives(&self) -> Vec<String> {
        let mut names: Vec<String> = self.followed.read().unwrap().keys().cloned().collect();
        names.sort();
        names
    }

    /// Keep what a connected hive told last
    pub fn update_hive(&self, hive_id: &str, snapshot: HiveSnapshot) {
        self.online.send_modify(|hives| {
            hives.insert(hive_id.to_string(), snapshot);
        });
    }

    /// Forget a hive that is no longer connected, so that its workers can not be scheduled
    pub fn remove_hive(&self, hive_id: &str) {
        self.online.send_if_modified(|hives| hives.remove(hive_id).is_some());
    }

    /// Whether a hive is connected
    pub fn is_online(&self, hive_id: &str) -> bool {
        self.online.borrow().contains_key(hive_id)
    }

    /// The connected hives by name, and a sign of each change
    pub fn online(&self) -> watch::Receiver<BTreeMap<String, HiveSnapshot>> {
        self.online.subscribe()
    }

    /// Pick the ready worker with the fewest requests that serves the model `query` means, and tell its hive.
    pub fn find_best_worker_for_model(&self, query: &str) -> Result<(String, WorkerInfo), NoSingleModel> {
        let hives = self.online.borrow();
        let ready = || {
            let workers = hives.iter().flat_map(|(hive, snapshot)| snapshot.workers.iter().map(move |w| (hive, w)));
            workers.filter(|(_, worker)| worker.state == WorkerState::Ready)
        };
        let model = resolve(query, ready().map(|(_, worker)| worker.model.as_str()))?;
        let in_flight = self.in_flight.lock().unwrap();
        ready()
            .filter(|(_, worker)| worker.model == model)
            .min_by_key(|(hive, worker)| {
                let ours = in_flight.get(&((*hive).clone(), worker.id.clone())).copied().unwrap_or(0);
                ours.max(worker.active)
            })
            .map(|(hive, worker)| (hive.clone(), worker.clone()))
            .ok_or(NoSingleModel::NotFound)
    }

    /// Count a request against a worker until the returned guard is dropped
    pub fn begin_request(&self, hive_id: &str, worker_id: &str) -> InFlightGuard {
        let key = (hive_id.to_string(), worker_id.to_string());
        *self.in_flight.lock().unwrap().entry(key.clone()).or_insert(0) += 1;
        InFlightGuard { key, in_flight: self.in_flight.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbee_contract::{Backend, WorkerKind};

    fn worker(id: &str, model: &str, active: u32) -> WorkerInfo {
        WorkerInfo {
            id: id.into(),
            kind: WorkerKind::Llm,
            backend: Backend::Cpu,
            device: 0,
            model: model.into(),
            state: WorkerState::Ready,
            active,
            job_id: None,
            reason: None,
        }
    }

    fn registry(hives: &[(&str, Vec<WorkerInfo>)]) -> TelemetryRegistry {
        let registry = TelemetryRegistry::new();
        for (hive, workers) in hives {
            registry.update_hive(hive, HiveSnapshot { devices: vec![], workers: workers.clone() });
        }
        registry
    }

    fn best(registry: &TelemetryRegistry, model: &str) -> Result<(String, String), NoSingleModel> {
        registry.find_best_worker_for_model(model).map(|(hive, worker)| (hive, worker.id))
    }

    fn found(hive: &str, worker: &str) -> Result<(String, String), NoSingleModel> {
        Ok((hive.into(), worker.into()))
    }

    #[test]
    fn the_best_worker_has_the_fewest_requests() {
        // Ids are unique only within a hive.
        let registry = registry(&[
            ("a", vec![worker("w", "llama", 0), worker("x", "other", 0)]),
            ("b", vec![worker("w", "llama", 1)]),
        ]);
        assert_eq!(best(&registry, "llama"), found("a", "w"));
        // Ours, of which the hive did not tell yet
        let requests = [registry.begin_request("a", "w"), registry.begin_request("a", "w")];
        assert_eq!(best(&registry, "llama"), found("b", "w"));
        drop(requests);
        assert_eq!(best(&registry, "llama"), found("a", "w"));
        assert_eq!(best(&registry, "missing"), Err(NoSingleModel::NotFound));
    }

    #[test]
    fn only_a_ready_worker_of_a_connected_hive_is_found() {
        for state in [WorkerState::Starting, WorkerState::Stopping, WorkerState::Failed] {
            let registry = registry(&[("a", vec![WorkerInfo { state, ..worker("w", "llama", 0) }])]);
            assert_eq!(best(&registry, "llama"), Err(NoSingleModel::NotFound), "{state:?}");
        }
        let registry = registry(&[("a", vec![worker("w", "llama", 0)])]);
        registry.remove_hive("a");
        assert_eq!(best(&registry, "llama"), Err(NoSingleModel::NotFound));
        assert!(!registry.is_online("a"));
    }

    #[test]
    fn a_repository_finds_the_worker_of_its_only_running_file() {
        let registry = registry(&[("a", vec![worker("w", "org/repo:q4.gguf", 0), worker("x", "org/repo:q4.gguf", 0)])]);
        assert!(best(&registry, "org/repo").is_ok());
        assert!(best(&registry, "hf:org/repo:q4.gguf").is_ok());

        let q8 = HiveSnapshot { devices: vec![], workers: vec![worker("w", "org/repo:q8.gguf", 0)] };
        registry.update_hive("b", q8);
        let files = vec!["org/repo:q4.gguf".to_string(), "org/repo:q8.gguf".to_string()];
        assert_eq!(best(&registry, "org/repo"), Err(NoSingleModel::Several(files)));
        assert_eq!(best(&registry, "org/repo:q8.gguf"), found("b", "w"));
    }
}
