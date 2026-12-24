//! Check daemon status on LOCAL machine
//!
//!
//! # Types/Utils Used
//! - None (uses reqwest directly for HTTP health checks)
//! - Provides check_daemon_health() for health status verification
//!
//! # Requirements
//!
//! ## Input
//! - `health_url`: Health endpoint URL (e.g., "http://localhost:7835/health")
//!
//! ## Process
//! 1. HTTP GET to health endpoint
//!    - Use: `reqwest::get(health_url)`
//!    - Timeout: 2 seconds
//!    - Return: true if 200 OK, false otherwise
//!
//! ## Error Handling
//! - Connection timeout → return false (daemon not running)
//! - Connection refused → return false (daemon not running)
//! - HTTP error → return false (daemon unhealthy)
//!
//! ## Example
//! ```rust,no_run
//! use lifecycle_local::check_daemon_health;
//!
//! # async fn example() {
//! let status = check_daemon_health(Some("http://localhost:7835/health"), "rbee-hive").await;
//! if status.is_running {
//!     println!("Daemon is running");
//! } else {
//!     println!("Daemon is not running");
//! }
//! # }
//! ```

// Import get_binary_mode for build mode detection
use crate::utils::{check_binary_exists, get_binary_mode, CheckMode};
use lifecycle_shared::BINARY_INSTALL_DIR;

// Import shared types and utilities
pub use lifecycle_shared::{check_health_http, DaemonStatus};

/// Check daemon health and installation status
///
/// BREAKING CHANGE: Callers must now handle DaemonStatus struct
///
/// # Arguments
/// - `health_url`: Health endpoint URL (e.g., "http://localhost:7833/health"), `None` when it does not run
/// - `daemon_name`: Name of daemon binary (e.g., "queen-rbee")
///
/// # Implementation
/// 1. Check if running via HTTP health endpoint
/// 2. Check if installed: Check ~/.local/bin/{daemon_name} or target/ exists
///
/// # Optimization
/// If daemon is running, skip installation check (must be installed to run)
pub async fn check_daemon_health(
    health_url: Option<&str>,
    daemon_name: &str,
) -> DaemonStatus {
    // Step 1: Check if running via HTTP Use shared function)
    let is_running = match health_url {
        Some(health_url) => check_health_http(health_url).await,
        None => false,
    };

    // Step 2: Check if installed (only if not running - optimization)
    // This determines if "Uninstall" button should be enabled
    let is_installed = if is_running {
        true // If running, must be installed (or dev build, but still "exists")
    } else {
        // Only check ~/.local/bin/, NOT target/debug/ or target/release/
        check_binary_exists(daemon_name, CheckMode::InstalledOnly).await
    };

    // Step 3: Detect build mode if installed
    let build_mode = if is_installed {
        // Try to detect build mode from installed binary
        if let Ok(home) = std::env::var("HOME") {
            let installed_path = std::path::PathBuf::from(&home)
                .join(BINARY_INSTALL_DIR)
                .join(daemon_name);
            
            // Try to get build mode (may fail if binary doesn't support --build-info)
            get_binary_mode(&installed_path).ok()
        } else {
            None
        }
    } else {
        None
    };

    DaemonStatus {
        is_running,
        is_installed,
        build_mode,
        hostname: "localhost".to_string(),
        user: whoami::username(),
        port: 22,
    }
}
