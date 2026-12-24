// Purpose: System monitoring for rbee-hive
// Status: STUB - Awaiting implementation

#![warn(missing_docs)]
#![warn(clippy::all)]

//! rbee-hive-monitor
//!
//! Cross-platform process monitoring and resource management for rbee-hive workers.
//!
//! Provides:
//! - Starting processes with resource limits (cgroup on Linux)
//! - Monitoring process resources (CPU, memory, I/O)
//! - Grouping processes for management
//! - Cross-platform abstraction (Linux, macOS, Windows)

use serde::{Deserialize, Serialize};

// Platform-specific imports

/// Configuration for process monitoring
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorConfig {
    /// Service group (e.g., "llm", "embedding")
    pub group: String,
    
    /// Instance identifier (usually port number)
    pub instance: String,
    
    /// CPU limit (e.g., "200%" = 2 cores, "100%" = 1 core)
    /// Linux: Enforced via cgroup
    /// macOS/Windows: Best-effort or not supported
    pub cpu_limit: Option<String>,
    
    /// Memory limit (e.g., "4G", "512M")
    /// Linux: Enforced via cgroup
    /// macOS: Enforced via launchd (if used)
    /// Windows: Enforced via Job Objects (if used)
    pub memory_limit: Option<String>,
}

// Process monitoring implementation
mod monitor;
mod telemetry;

pub use monitor::ProcessMonitor;
pub use telemetry::{collect_all_workers, collect_group, collect_instance};
