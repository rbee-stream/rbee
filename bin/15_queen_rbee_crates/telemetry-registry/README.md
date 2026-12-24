# queen-rbee-telemetry-registry

**TEAM-284**: Hive registry for queen-rbee

## Purpose

Tracks hive state in RAM while its telemetry stream is connected. It also holds the workers that the hives report.

## Architecture

```text
Queen → GET /v1/heartbeats/stream on the hive → TelemetryRegistry
```

## Usage

```rust
use queen_rbee_telemetry_registry::TelemetryRegistry;
use rbee_contract::{HealthStatus, HiveInfo, OperationalStatus};

let registry = TelemetryRegistry::new();

// The queen opened the hive's stream
let hive = HiveInfo {
    id: "localhost".to_string(),
    hostname: "127.0.0.1".to_string(),
    port: 9200,
    operational_status: OperationalStatus::Ready,
    health_status: HealthStatus::Healthy,
    version: "0.1.0".to_string(),
};

registry.register_hive(hive);

// Query hives
let online = registry.list_online_hives();
let count = registry.count_online();

// The stream broke
registry.remove_hive("localhost");
```

## API

### Core Operations
- `new()` - Create empty registry
- `follow_hive(id, url)` - Remember where a hive is, before it is connected
- `followed_url(id)` - URL of a hive, connected or not
- `register_hive(hive)` - Add a hive when its stream is open
- `get_hive(id)` - Get hive by ID
- `remove_hive(id)` - Remove a hive and its workers when its stream breaks

### Queries
- `followed_hives()` - Names of all hives, connected or not
- `list_online_hives()` - Connected hives
- `count_online()` - Count of online hives
- `count_available()` - The same count

## Thread Safety

Uses `RwLock` for concurrent access:
- Multiple readers can access simultaneously
- Writers get exclusive access
- No deadlocks or race conditions
