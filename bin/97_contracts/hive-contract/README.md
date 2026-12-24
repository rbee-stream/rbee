# hive-contract

**TEAM-284**: Contract definition for hive implementations

## Purpose

Defines the types and protocols that ALL hives must implement. Mirrors `worker-contract` but for hives.

## Architecture

```text
shared-contract (common types)
    ↓
hive-contract (hive-specific types)
    ↓
rbee-hive (implementation)
```

## Types

### HiveInfo (`types.rs`)
Complete hive state:
- `id` - Hive identifier
- `hostname` - IP/hostname
- `port` - HTTP port
- `operational_status` - Ready/Busy/Stopped
- `health_status` - Healthy/Degraded/Unhealthy
- `version` - Hive version

### API Specification (`api.rs`)
Required HTTP endpoints:
- `GET /health` - Health check
- `GET /capabilities` - Device capabilities
- `POST /workers` - Spawn worker
- `GET /workers` - List workers

## Usage

```rust
use hive_contract::HiveInfo;
use shared_contract::{OperationalStatus, HealthStatus};

// Create hive info
let hive = HiveInfo {
    id: "localhost".to_string(),
    hostname: "127.0.0.1".to_string(),
    port: 7835,
    operational_status: OperationalStatus::Ready,
    health_status: HealthStatus::Healthy,
    version: "0.1.0".to_string(),
};
```

## Relationship to worker-contract

| Aspect | worker-contract | hive-contract |
|--------|----------------|---------------|
| **Component** | Worker | Hive |
| **Info Type** | WorkerInfo | HiveInfo |

Both use `shared-contract` for common types.
