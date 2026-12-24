//! Start configuration shared between lifecycle-local and lifecycle-ssh
//!

use serde::{Deserialize, Serialize};

/// Configuration for HTTP-based daemons
///
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HttpDaemonConfig {
    /// Daemon name (e.g., "queen-rbee", "rbee-hive")
    pub daemon_name: String,

    /// Health check URL (e.g., "http://localhost:7833/health")
    pub health_url: String,

    /// Command-line arguments for daemon
    #[serde(default)]
    pub args: Vec<String>,

    /// Maximum health check attempts (default: 10)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_health_attempts: Option<usize>,

    /// Initial health check delay in ms (default: 200)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health_initial_delay_ms: Option<u64>,

    /// Process ID (required for signal-based shutdown)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,

    /// Graceful shutdown timeout in seconds (default: 5)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graceful_timeout_secs: Option<u64>,
}

impl HttpDaemonConfig {
    /// Create new HttpDaemonConfig
    pub fn new(daemon_name: impl Into<String>, health_url: impl Into<String>) -> Self {
        Self {
            daemon_name: daemon_name.into(),
            health_url: health_url.into(),
            args: Vec::new(),
            max_health_attempts: None,
            health_initial_delay_ms: None,
            pid: None,
            graceful_timeout_secs: None,
        }
    }

    /// Set command-line arguments
    pub fn with_args(mut self, args: Vec<String>) -> Self {
        self.args = args;
        self
    }

    /// Set maximum health check attempts
    pub fn with_max_health_attempts(mut self, attempts: usize) -> Self {
        self.max_health_attempts = Some(attempts);
        self
    }

    /// Set initial health check delay
    pub fn with_health_initial_delay_ms(mut self, delay_ms: u64) -> Self {
        self.health_initial_delay_ms = Some(delay_ms);
        self
    }

    /// Set process ID
    pub fn with_pid(mut self, pid: u32) -> Self {
        self.pid = Some(pid);
        self
    }

    /// Set graceful shutdown timeout
    pub fn with_graceful_timeout_secs(mut self, timeout_secs: u64) -> Self {
        self.graceful_timeout_secs = Some(timeout_secs);
        self
    }
}

/// Generate shell command to start daemon in background
///
/// Shared logic extracted from lifecycle-local and lifecycle-ssh
///
/// Uses nohup to detach from terminal and captures PID
///
/// # Example
/// ```rust,ignore
/// let cmd = build_start_command("/usr/local/bin/rbee-hive", &["--port", "7835"]);
/// // Returns: "nohup /usr/local/bin/rbee-hive --port 7835 > /dev/null 2>&1 & echo $!"
/// ```
pub fn build_start_command(binary_path: &str, args: &[String]) -> String {
    if args.is_empty() {
        format!("nohup {} > /dev/null 2>&1 & echo $!", binary_path)
    } else {
        let args_str = args.join(" ");
        format!("nohup {} {} > /dev/null 2>&1 & echo $!", binary_path, args_str)
    }
}
