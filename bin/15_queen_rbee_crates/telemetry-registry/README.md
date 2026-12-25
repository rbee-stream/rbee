# queen-rbee-telemetry-registry

Which hives the queen follows, and the last snapshot of each one whose state stream is connected.

```rust
let registry = TelemetryRegistry::new();
registry.follow_hive("gpu", "http://10.0.0.5:7835");

registry.update_hive("gpu", snapshot); // each event of GET /v1/state/stream on the hive
let (hive, worker) = registry.find_best_worker_for_model("org/repo")?; // only workers that are ready
let _request = registry.begin_request(&hive, &worker.id); // counts until it is dropped

registry.remove_hive("gpu"); // the stream broke
```

`online()` gives the snapshots of the connected hives and tells each change.
