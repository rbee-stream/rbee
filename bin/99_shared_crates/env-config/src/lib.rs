//! Environment variable configuration helpers
//!
//! Centralized environment variable loading
//!
//! Provides type-safe access to environment variables with sensible defaults.
//! All hardcoded ports and URLs should use this module instead.

use std::env;

/// Get environment variable or return default value
fn get_env_or_default(key: &str, default: &str) -> String {
    env::var(key).unwrap_or_else(|_| default.to_string())
}

/// Get environment variable as u16 port number
fn get_port_or_default(key: &str, default: u16) -> u16 {
    env::var(key)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

// ============================================================
// Backend Service Configuration
// ============================================================

/// Get Queen-rbee port (default: 7833)
pub fn queen_port() -> u16 {
    get_port_or_default("QUEEN_PORT", 7833)
}

/// Get Queen-rbee URL (default: http://localhost:7833)
pub fn queen_url() -> String {
    get_env_or_default("QUEEN_URL", "http://localhost:7833")
}

/// Get Rbee-hive port (default: 7835)
pub fn hive_port() -> u16 {
    get_port_or_default("HIVE_PORT", 7835)
}

/// Get Rbee-hive URL (default: http://localhost:7835)
pub fn hive_url() -> String {
    get_env_or_default("HIVE_URL", "http://localhost:7835")
}

/// Get LLM worker port (default: 8080)
pub fn llm_worker_port() -> u16 {
    get_port_or_default("LLM_WORKER_PORT", 8080)
}

/// Get LLM worker URL (default: http://localhost:8080)
pub fn llm_worker_url() -> String {
    get_env_or_default("LLM_WORKER_URL", "http://localhost:8080")
}

/// Get SD worker port (default: 8081)
pub fn sd_worker_port() -> u16 {
    get_port_or_default("SD_WORKER_PORT", 8081)
}

/// Get SD worker URL (default: http://localhost:8081)
pub fn sd_worker_url() -> String {
    get_env_or_default("SD_WORKER_URL", "http://localhost:8081")
}

/// Get ComfyUI worker port (default: 8188)
pub fn comfy_worker_port() -> u16 {
    get_port_or_default("COMFY_WORKER_PORT", 8188)
}

/// Get ComfyUI worker URL (default: http://localhost:8188)
pub fn comfy_worker_url() -> String {
    get_env_or_default("COMFY_WORKER_URL", "http://localhost:8188")
}

/// Get vLLM worker port (default: 8000)
pub fn vllm_worker_port() -> u16 {
    get_port_or_default("VLLM_WORKER_PORT", 8000)
}

/// Get vLLM worker URL (default: http://localhost:8000)
pub fn vllm_worker_url() -> String {
    get_env_or_default("VLLM_WORKER_URL", "http://localhost:8000")
}

/// Get worker catalog port (default: 8787)
pub fn worker_catalog_port() -> u16 {
    get_port_or_default("WORKER_CATALOG_PORT", 8787)
}

/// Get worker catalog URL (default: https://gwc.rbee.stream, the public catalog).
/// For the local catalog dev server, set `WORKER_CATALOG_URL=http://localhost:7811`.
pub fn worker_catalog_url() -> String {
    get_env_or_default("WORKER_CATALOG_URL", "https://gwc.rbee.stream")
}

// ============================================================
// Frontend Development Configuration
// ============================================================

/// Get Keeper dev port (default: 5173)
pub fn keeper_dev_port() -> u16 {
    get_port_or_default("KEEPER_DEV_PORT", 5173)
}

/// Get Queen UI dev port (default: 7834)
pub fn queen_ui_dev_port() -> u16 {
    get_port_or_default("QUEEN_UI_DEV_PORT", 7834)
}

/// Get Hive UI dev port (default: 7836)
pub fn hive_ui_dev_port() -> u16 {
    get_port_or_default("HIVE_UI_DEV_PORT", 7836)
}

/// Get LLM Worker UI dev port (default: 7837)
pub fn llm_worker_ui_dev_port() -> u16 {
    get_port_or_default("LLM_WORKER_UI_DEV_PORT", 7837)
}

// ============================================================
// External Service Configuration
// ============================================================

/// Get Hugging Face base URL (default: https://huggingface.co)
pub fn huggingface_base_url() -> String {
    get_env_or_default("HUGGINGFACE_BASE_URL", "https://huggingface.co")
}

/// Get GitHub releases base URL (default: https://github.com)
pub fn github_releases_base_url() -> String {
    get_env_or_default("GITHUB_RELEASES_BASE_URL", "https://github.com")
}

// ============================================================
// Hive Configuration
// ============================================================

/// Get Hive ID (default: localhost)
pub fn hive_id() -> String {
    get_env_or_default("HIVE_ID", "localhost")
}

/// Get Queen URL for hive heartbeat (default: http://localhost:7833)
pub fn hive_queen_url() -> String {
    get_env_or_default("HIVE_QUEEN_URL", "http://localhost:7833")
}

// ============================================================
// Development Settings
// ============================================================

/// Check if development mode is enabled (default: true)
pub fn is_dev_mode() -> bool {
    env::var("DEV_MODE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(true)
}

/// Check if HTTPS should be used (default: false)
pub fn use_https() -> bool {
    env::var("USE_HTTPS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(false)
}

// ============================================================
// Network binding
// ============================================================

fn bind_ip_from(key: &str) -> std::net::IpAddr {
    match env::var(key) {
        Ok(s) => s.parse().unwrap_or_else(|_| {
            eprintln!("warning: {key}={s:?} is not an IP address, binding to 127.0.0.1");
            std::net::IpAddr::from([127, 0, 0, 1])
        }),
        Err(_) => std::net::IpAddr::from([127, 0, 0, 1]),
    }
}

/// Address for queen and hive to listen on.
///
/// Defaults to loopback, so the unauthenticated job APIs are not reachable from the
/// network. Set `RBEE_BIND_ADDR=0.0.0.0` to expose a daemon on purpose.
pub fn bind_addr(port: u16) -> std::net::SocketAddr {
    std::net::SocketAddr::new(bind_ip_from("RBEE_BIND_ADDR"), port)
}

/// Address for worker processes to listen on.
///
/// `RBEE_WORKER_BIND_ADDR`, else the hive's `RBEE_BIND_ADDR` (a queen that reaches the
/// hive must also reach its workers), else loopback.
pub fn worker_bind_addr(port: u16) -> std::net::SocketAddr {
    let key = if env::var_os("RBEE_WORKER_BIND_ADDR").is_some() { "RBEE_WORKER_BIND_ADDR" } else { "RBEE_BIND_ADDR" };
    std::net::SocketAddr::new(bind_ip_from(key), port)
}

/// Bearer token a worker requires: `LLORCH_API_TOKEN`, else the shared `RBEE_TOKEN`.
/// Empty means no auth.
pub fn worker_api_token() -> String {
    env::var("LLORCH_API_TOKEN")
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .or_else(shared_token)
        .unwrap_or_default()
}

// ============================================================
// Remote hives and shared auth
// ============================================================

/// Shared secret between queen, hives and workers (`RBEE_TOKEN`), if set.
///
/// When set, hives require it as `Authorization: Bearer <token>` from non-browser
/// clients, workers spawned by a hive require it too, and rbee clients send it.
/// Set it whenever a hive or worker listens on a non-loopback address.
pub fn shared_token() -> Option<String> {
    env::var("RBEE_TOKEN").ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

/// Remote hives the queen should use, from `RBEE_HIVES`.
///
/// Format: comma-separated `name=url`, e.g. `gpu=http://100.95.170.19:7835`.
/// Malformed entries are skipped with a warning on stderr.
pub fn configured_hives() -> Vec<(String, String)> {
    parse_hives(&env::var("RBEE_HIVES").unwrap_or_default())
}

fn parse_hives(value: &str) -> Vec<(String, String)> {
    value
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .filter_map(|entry| match entry.split_once('=') {
            Some((name, url)) if !name.trim().is_empty() && url.trim().starts_with("http") => {
                Some((name.trim().to_string(), url.trim().trim_end_matches('/').to_string()))
            }
            _ => {
                eprintln!("warning: ignoring RBEE_HIVES entry {entry:?} (expected name=http://host:port)");
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_ports() {
        // Test that defaults work when env vars are not set
        assert_eq!(queen_port(), 7833);
        assert_eq!(hive_port(), 7835);
        assert_eq!(llm_worker_port(), 8080);
        assert_eq!(worker_catalog_port(), 8787);
    }

    #[test]
    fn test_default_urls() {
        assert_eq!(queen_url(), "http://localhost:7833");
        assert_eq!(hive_url(), "http://localhost:7835");
        assert_eq!(worker_catalog_url(), "https://gwc.rbee.stream");
    }

    #[test]
    fn test_external_urls() {
        assert_eq!(huggingface_base_url(), "https://huggingface.co");
        assert_eq!(github_releases_base_url(), "https://github.com");
    }

    #[test]
    fn test_parse_hives() {
        assert_eq!(
            parse_hives(" gpu=http://100.95.170.19:7835/ , bad, mac=http://mac:7835"),
            vec![
                ("gpu".to_string(), "http://100.95.170.19:7835".to_string()),
                ("mac".to_string(), "http://mac:7835".to_string()),
            ]
        );
        assert!(parse_hives("").is_empty());
    }

    #[test]
    fn test_bind_addr_defaults_to_loopback() {
        assert!(bind_addr(7833).ip().is_loopback());
        assert!(worker_bind_addr(8080).ip().is_loopback());
    }

    #[test]
    fn test_dev_mode_defaults() {
        // Without env var set, should default to true
        assert!(is_dev_mode());
        assert!(!use_https());
    }
}
