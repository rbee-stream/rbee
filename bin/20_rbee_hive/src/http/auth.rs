//! Browser pairing, bearer tokens and the origin allow-list
//!
//! The rbee.stream website talks to rbee-hive straight from the user's browser. Without
//! a check, any page the user visits could POST jobs to `http://localhost:7835`. This
//! module closes that hole while leaving non-browser clients (keeper CLI, queen-rbee,
//! curl) and the hive's own UI working as before.
//!
//! # Who needs a token
//!
//! A request is classified by its `Origin` and `Sec-Fetch-Site` headers:
//!
//! - **Non-browser** (no `Origin`, no cross-site `Sec-Fetch-Site`): no token. Browsers
//!   always send `Origin` on cross-origin `fetch`/`EventSource`, and `Sec-Fetch-Site`
//!   on everything else (e.g. `<img src>`), so a web page cannot pose as this.
//! - **Same origin** (the hive's own UI, `Origin` equals `http://<Host>` and the host is
//!   loopback, an IP literal, this machine's hostname or listed in
//!   `RBEE_HIVE_TRUSTED_HOSTS`): no token. The host check stops DNS rebinding.
//! - **Local rbee app** (Tauri keeper webview; in debug builds also the rbee UI Vite dev
//!   servers on localhost): no token. Only software on the user's own machine can send
//!   these origins.
//! - **Allow-listed website** (`https://rbee.stream`, the marketplace dev server on
//!   localhost, extra origins from `RBEE_HIVE_ALLOWED_ORIGINS`): token required.
//! - **Any other browser origin**: 403.
//!
//! # Pairing
//!
//! At startup the hive prints a one-time code (`XXXX-XXXX`). `POST /v1/pair` with
//! `{"code": "..."}` returns `{"token": "..."}`; the code then rotates and the new one
//! is printed. The token goes in `Authorization: Bearer <token>`. `EventSource` cannot
//! set headers, so the job stream also accepts `?token=<token>`. Tokens are stored as
//! SHA-256 hashes in `~/.config/rbee/hive-tokens.json` (override with
//! `RBEE_HIVE_TOKENS_FILE`) and survive restarts. `DELETE /v1/pair` revokes the token
//! it is sent with.

use axum::{
    extract::{Request, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

/// Public website origins that may use the hive after pairing.
const WEBSITE_ORIGINS: &[&str] = &["https://rbee.stream", "https://www.rbee.stream"];

/// Dev servers of the website (marketplace, `frontend/packages/shared-config/src/ports.ts`).
/// Treated like the public website: token required.
const WEBSITE_DEV_PORTS: &[u16] = &[7823];

/// rbee's own UI dev servers (ports.ts: keeper 7843, queen 7844, hive 7845; env-config:
/// keeper 5173, queen 7834, hive 7836). Trusted without a token in debug builds only.
const LOCAL_UI_DEV_PORTS: &[u16] = &[7843, 7844, 7845, 5173, 7834, 7836];

/// Origins of the Tauri keeper webview (Linux/macOS, Windows).
const TAURI_ORIGINS: &[&str] = &["tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"];

/// Failed pairing attempts allowed before the code is replaced.
const MAX_FAILED_PAIR_ATTEMPTS: u32 = 10;

/// Pairing code alphabet: no 0/O, 1/I/L.
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const CODE_LEN: usize = 8;

/// Who sent a request, as far as auth is concerned
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    /// No browser markers: CLI, queen-rbee, curl
    NonBrowser,
    /// The hive's own UI
    SameOrigin,
    /// Tauri keeper or (debug builds) a local rbee UI dev server
    LocalApp,
    /// An allow-listed website: needs a token
    Website(String),
    /// Some other browser origin (`None` when the browser sent no `Origin`)
    Forbidden(Option<String>),
}

/// Origin and host policy
#[derive(Debug, Clone)]
pub struct OriginPolicy {
    website_origins: HashSet<String>,
    local_app_origins: HashSet<String>,
    trusted_hosts: HashSet<String>,
}

impl OriginPolicy {
    /// Policy from the built-in lists plus `RBEE_HIVE_ALLOWED_ORIGINS` and
    /// `RBEE_HIVE_TRUSTED_HOSTS` (both comma-separated).
    pub fn from_env() -> Self {
        let extra_origins = env_list("RBEE_HIVE_ALLOWED_ORIGINS");
        let extra_hosts = env_list("RBEE_HIVE_TRUSTED_HOSTS");
        Self::new(cfg!(debug_assertions), &extra_origins, &extra_hosts, system_hostname())
    }

    /// Build a policy. `trust_local_dev_uis` adds rbee's UI dev servers as local apps.
    pub fn new(
        trust_local_dev_uis: bool,
        extra_origins: &[String],
        extra_hosts: &[String],
        hostname: Option<String>,
    ) -> Self {
        let mut website_origins: HashSet<String> =
            WEBSITE_ORIGINS.iter().map(|s| s.to_string()).collect();
        for port in WEBSITE_DEV_PORTS {
            website_origins.extend(loopback_origins(*port));
        }
        website_origins.extend(extra_origins.iter().map(|o| normalize_origin(o)));

        let mut local_app_origins: HashSet<String> =
            TAURI_ORIGINS.iter().map(|s| s.to_string()).collect();
        if trust_local_dev_uis {
            for port in LOCAL_UI_DEV_PORTS {
                local_app_origins.extend(loopback_origins(*port));
            }
        }

        let mut trusted_hosts: HashSet<String> = ["localhost"].iter().map(|s| s.to_string()).collect();
        if let Some(h) = hostname {
            let h = h.to_ascii_lowercase();
            trusted_hosts.insert(format!("{}.local", h));
            trusted_hosts.insert(h);
        }
        trusted_hosts.extend(extra_hosts.iter().map(|h| h.to_ascii_lowercase()));

        Self { website_origins, local_app_origins, trusted_hosts }
    }

    /// True if the CORS layer should answer this origin.
    pub fn cors_allows(&self, origin: &str) -> bool {
        let origin = normalize_origin(origin);
        self.website_origins.contains(&origin) || self.local_app_origins.contains(&origin)
    }

    /// Classify a request from its headers.
    pub fn classify(&self, headers: &HeaderMap) -> Caller {
        let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
        let fetch_site = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok());

        let Some(origin) = origin else {
            return match fetch_site {
                Some("cross-site") | Some("same-site") => Caller::Forbidden(None),
                _ => Caller::NonBrowser,
            };
        };
        let origin = normalize_origin(origin);

        if let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) {
            let host = host.to_ascii_lowercase();
            if origin == format!("http://{}", host) && self.is_trusted_host(&host) {
                return Caller::SameOrigin;
            }
        }
        if self.local_app_origins.contains(&origin) {
            return Caller::LocalApp;
        }
        if self.website_origins.contains(&origin) {
            return Caller::Website(origin);
        }
        Caller::Forbidden(Some(origin))
    }

    /// Host (with optional port) the hive may be reached at for same-origin requests.
    fn is_trusted_host(&self, host_with_port: &str) -> bool {
        let host = strip_port(host_with_port);
        let bare = host.trim_start_matches('[').trim_end_matches(']');
        bare.parse::<std::net::IpAddr>().is_ok()
            || host.ends_with(".localhost")
            || self.trusted_hosts.contains(host)
    }
}

/// Pairing code with its failure count
struct PairingCode {
    code: String,
    failures: u32,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct TokenFile {
    tokens: Vec<StoredToken>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredToken {
    /// Hex SHA-256 of the token
    sha256: String,
    /// Origin that paired, if any
    origin: Option<String>,
    created_at: String,
}

/// Shared auth state
pub struct AuthState {
    hive_id: String,
    policy: OriginPolicy,
    code: Mutex<PairingCode>,
    tokens: RwLock<Vec<StoredToken>>,
    store_path: Option<PathBuf>,
    /// `RBEE_TOKEN`: when set, non-browser callers (queen, CLI) must present it
    shared_token_sha256: Option<String>,
}

impl AuthState {
    /// Create auth state, loading saved tokens from `store_path` if given.
    pub fn new(hive_id: String, policy: OriginPolicy, store_path: Option<PathBuf>) -> Self {
        let tokens = store_path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str::<TokenFile>(&s).ok())
            .map(|f| f.tokens)
            .unwrap_or_default();
        Self {
            hive_id,
            policy,
            code: Mutex::new(PairingCode { code: generate_code(), failures: 0 }),
            tokens: RwLock::new(tokens),
            store_path,
            shared_token_sha256: env_config::shared_token().map(|t| sha256_hex(&t)),
        }
    }

    /// Require `token` from non-browser callers (`None` = no requirement)
    pub fn with_shared_token(mut self, token: Option<&str>) -> Self {
        self.shared_token_sha256 = token.map(sha256_hex);
        self
    }

    /// True if no shared token is configured, or `token` is it.
    /// Compares SHA-256 digests, so timing does not reveal the token.
    fn shared_token_ok(&self, token: Option<&str>) -> bool {
        match &self.shared_token_sha256 {
            None => true,
            Some(expected) => token.is_some_and(|t| sha256_hex(t) == *expected),
        }
    }

    /// Default token file: `$RBEE_HIVE_TOKENS_FILE`, else `$XDG_CONFIG_HOME/rbee/hive-tokens.json`,
    /// else `~/.config/rbee/hive-tokens.json`.
    pub fn default_store_path() -> Option<PathBuf> {
        if let Ok(p) = std::env::var("RBEE_HIVE_TOKENS_FILE") {
            return Some(PathBuf::from(p));
        }
        let config = std::env::var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .ok()
            .or_else(|| std::env::var("HOME").ok().map(|h| PathBuf::from(h).join(".config")))?;
        Some(config.join("rbee").join("hive-tokens.json"))
    }

    /// The origin policy (shared with the CORS layer).
    pub fn policy(&self) -> &OriginPolicy {
        &self.policy
    }

    /// Current pairing code, formatted `XXXX-XXXX`.
    pub fn pairing_code(&self) -> String {
        format_code(&self.code.lock().expect("pairing code lock").code)
    }

    /// Number of paired tokens.
    pub fn token_count(&self) -> usize {
        self.tokens.read().expect("token lock").len()
    }

    /// Print the pairing code banner to stderr.
    pub fn announce_code(&self) {
        let code = self.pairing_code();
        eprintln!();
        eprintln!("🔑 [HIVE] Pairing code: {}", code);
        eprintln!("   Enter it on https://rbee.stream to connect this machine.");
        eprintln!("   (one-time; a new code is printed after each pairing)");
        eprintln!();
        observability_narration_core::n!("pairing_code", "🔑 Pairing code: {}", code);
    }

    /// Trade a pairing code for a new token. Rotates the code on success, and after
    /// too many failures.
    fn pair(&self, code: &str, origin: Option<String>) -> Result<String, PairError> {
        let mut current = self.code.lock().expect("pairing code lock");
        if !ct_eq(normalize_code(code).as_bytes(), current.code.as_bytes()) {
            current.failures += 1;
            if current.failures >= MAX_FAILED_PAIR_ATTEMPTS {
                *current = PairingCode { code: generate_code(), failures: 0 };
                drop(current);
                eprintln!("⚠️  [HIVE] Too many wrong pairing codes; the code was replaced.");
                self.announce_code();
            }
            return Err(PairError::InvalidCode);
        }
        *current = PairingCode { code: generate_code(), failures: 0 };
        drop(current);

        let token = generate_token();
        let stored = StoredToken {
            sha256: sha256_hex(&token),
            origin,
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        {
            let mut tokens = self.tokens.write().expect("token lock");
            tokens.push(stored);
            self.save(&tokens);
        }
        eprintln!("✅ [HIVE] A browser was paired.");
        self.announce_code();
        Ok(token)
    }

    /// True if `token` was issued by this hive and not revoked.
    pub fn verify(&self, token: &str) -> bool {
        let hash = sha256_hex(token);
        self.tokens.read().expect("token lock").iter().any(|t| t.sha256 == hash)
    }

    /// Revoke `token`. Returns false if it was not known.
    fn revoke(&self, token: &str) -> bool {
        let hash = sha256_hex(token);
        let mut tokens = self.tokens.write().expect("token lock");
        let before = tokens.len();
        tokens.retain(|t| t.sha256 != hash);
        let removed = tokens.len() != before;
        if removed {
            self.save(&tokens);
        }
        removed
    }

    fn save(&self, tokens: &[StoredToken]) {
        let Some(path) = &self.store_path else { return };
        if let Err(e) = write_token_file(path, tokens) {
            eprintln!("⚠️  [HIVE] Could not save paired tokens to {}: {}", path.display(), e);
        }
    }
}

fn write_token_file(path: &std::path::Path, tokens: &[StoredToken]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let json = serde_json::to_string_pretty(&TokenFile { tokens: tokens.to_vec() })?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(tmp, path)
}

enum PairError {
    InvalidCode,
}

// ============================================================================
// MIDDLEWARE
// ============================================================================

/// True for routes that need a token when called from a website.
fn is_protected_path(path: &str) -> bool {
    path == "/v1/capabilities" || path == "/v1/shutdown" || path == "/v1/jobs" || path.starts_with("/v1/jobs/")
}

/// True for the job event stream, which also accepts `?token=` (EventSource can't set headers).
fn accepts_query_token(method: &Method, path: &str) -> bool {
    method == Method::GET && path.starts_with("/v1/jobs/") && path.ends_with("/stream")
}

/// Bearer token from `Authorization`, or from `?token=` where allowed.
fn request_token(req: &Request) -> Option<String> {
    if let Some(value) = req.headers().get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        let mut parts = value.splitn(2, ' ');
        if let (Some(scheme), Some(token)) = (parts.next(), parts.next()) {
            if scheme.eq_ignore_ascii_case("bearer") && !token.trim().is_empty() {
                return Some(token.trim().to_string());
            }
        }
    }
    if accepts_query_token(req.method(), req.uri().path()) {
        return req.uri().query().and_then(|q| {
            url::form_urlencoded::parse(q.as_bytes())
                .find(|(k, _)| k == "token")
                .map(|(_, v)| v.into_owned())
        });
    }
    None
}

/// Enforce the pairing token on protected routes for website callers.
pub async fn require_token(State(auth): State<Arc<AuthState>>, req: Request, next: Next) -> Response {
    // CORS preflights are answered by the CORS layer; never gate them here.
    if req.method() == Method::OPTIONS || !is_protected_path(req.uri().path()) {
        return next.run(req).await;
    }
    match auth.policy.classify(req.headers()) {
        // Queen, CLI and scripts: open unless RBEE_TOKEN is set, then they must send it
        Caller::NonBrowser => {
            if auth.shared_token_ok(request_token(&req).as_deref()) {
                next.run(req).await
            } else {
                unauthorized("token_required", "This hive requires RBEE_TOKEN as a bearer token.")
            }
        }
        Caller::SameOrigin | Caller::LocalApp => next.run(req).await,
        Caller::Website(_) => match request_token(&req) {
            Some(token) if auth.verify(&token) => next.run(req).await,
            Some(_) => unauthorized("invalid_token", "This browser's pairing token is not valid. Pair again."),
            None => unauthorized("pairing_required", "Pair this browser with the hive first (POST /v1/pair)."),
        },
        Caller::Forbidden(origin) => forbidden(origin),
    }
}

fn unauthorized(error: &str, message: &str) -> Response {
    let mut res = (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({ "error": error, "message": message })),
    )
        .into_response();
    res.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    res
}

fn forbidden(origin: Option<String>) -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(serde_json::json!({
            "error": "origin_not_allowed",
            "message": format!(
                "Origin {} may not use this hive. Add it to RBEE_HIVE_ALLOWED_ORIGINS to allow it.",
                origin.as_deref().unwrap_or("(none)")
            ),
        })),
    )
        .into_response()
}

// ============================================================================
// PAIRING ENDPOINTS
// ============================================================================

/// `POST /v1/pair` request
#[derive(Debug, Deserialize)]
pub struct PairRequest {
    /// Pairing code shown by the hive (`XXXX-XXXX`; case, dashes and spaces ignored)
    pub code: String,
}

/// `POST /v1/pair` response
#[derive(Debug, Serialize)]
pub struct PairResponse {
    /// Bearer token for `Authorization: Bearer <token>`
    pub token: String,
    /// Always "Bearer"
    pub token_type: &'static str,
    /// The hive's id
    pub hive_id: String,
}

/// POST /v1/pair - trade the pairing code for a token
pub async fn handle_pair(
    State(auth): State<Arc<AuthState>>,
    headers: HeaderMap,
    Json(body): Json<PairRequest>,
) -> Response {
    let origin = match auth.policy.classify(&headers) {
        Caller::Forbidden(origin) => return forbidden(origin),
        Caller::Website(origin) => Some(origin),
        _ => headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()).map(str::to_string),
    };
    match auth.pair(&body.code, origin) {
        Ok(token) => Json(PairResponse { token, token_type: "Bearer", hive_id: auth.hive_id.clone() }).into_response(),
        Err(PairError::InvalidCode) => (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({
                "error": "invalid_code",
                "message": "That pairing code is wrong or was already used. Check the code the hive printed.",
            })),
        )
            .into_response(),
    }
}

/// DELETE /v1/pair - revoke the token this request carries
pub async fn handle_unpair(State(auth): State<Arc<AuthState>>, req: Request) -> Response {
    match request_token(&req) {
        Some(token) if auth.revoke(&token) => StatusCode::NO_CONTENT.into_response(),
        _ => unauthorized("invalid_token", "No valid pairing token was sent."),
    }
}

/// GET /v1/pair/code - current pairing code, for the keeper and the hive's own UI.
/// Refused for website and unknown browser origins.
pub async fn handle_pair_code(State(auth): State<Arc<AuthState>>, headers: HeaderMap) -> Response {
    match auth.policy.classify(&headers) {
        Caller::NonBrowser | Caller::SameOrigin | Caller::LocalApp => Json(serde_json::json!({
            "code": auth.pairing_code(),
            "paired_tokens": auth.token_count(),
        }))
        .into_response(),
        Caller::Website(origin) => forbidden(Some(origin)),
        Caller::Forbidden(origin) => forbidden(origin),
    }
}

// ============================================================================
// HELPERS
// ============================================================================

fn env_list(key: &str) -> Vec<String> {
    std::env::var(key)
        .map(|v| v.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect())
        .unwrap_or_default()
}

fn loopback_origins(port: u16) -> [String; 3] {
    [
        format!("http://localhost:{}", port),
        format!("http://127.0.0.1:{}", port),
        format!("http://[::1]:{}", port),
    ]
}

fn normalize_origin(origin: &str) -> String {
    origin.trim().trim_end_matches('/').to_ascii_lowercase()
}

fn strip_port(host: &str) -> &str {
    if host.starts_with('[') {
        // [::1]:7835
        return host.split(']').next().map(|h| &host[..h.len() + 1]).unwrap_or(host);
    }
    match host.rsplit_once(':') {
        Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host,
    }
}

fn system_hostname() -> Option<String> {
    #[cfg(unix)]
    {
        let mut buf = [0u8; 256];
        // SAFETY: buf is valid for buf.len() bytes; gethostname NUL-terminates on success.
        let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
        if rc == 0 {
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            let name = String::from_utf8_lossy(&buf[..end]).trim().to_string();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    std::env::var("HOSTNAME").ok().filter(|h| !h.is_empty())
}

fn generate_code() -> String {
    let mut rng = rand::rngs::OsRng;
    (0..CODE_LEN).map(|_| CODE_ALPHABET[rng.gen_range(0..CODE_ALPHABET.len())] as char).collect()
}

fn format_code(code: &str) -> String {
    format!("{}-{}", &code[..CODE_LEN / 2], &code[CODE_LEN / 2..])
}

fn normalize_code(code: &str) -> String {
    code.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect()
}

fn generate_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill(&mut bytes);
    format!("rbee_{}", hex(&bytes))
}

fn sha256_hex(s: &str) -> String {
    hex(&Sha256::digest(s.as_bytes()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(debug: bool) -> OriginPolicy {
        OriginPolicy::new(debug, &["https://staging.rbee.stream".into()], &[], Some("gpu-box".into()))
    }

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn non_browser_requests_need_no_token() {
        let p = policy(false);
        assert_eq!(p.classify(&headers(&[("host", "localhost:7835")])), Caller::NonBrowser);
        assert_eq!(p.classify(&headers(&[("sec-fetch-site", "none")])), Caller::NonBrowser);
    }

    #[test]
    fn cross_site_request_without_origin_is_forbidden() {
        // e.g. <img src="http://localhost:7835/v1/capabilities?queen_url=...">
        let p = policy(false);
        assert_eq!(p.classify(&headers(&[("sec-fetch-site", "cross-site")])), Caller::Forbidden(None));
    }

    #[test]
    fn hive_ui_same_origin_is_trusted() {
        let p = policy(false);
        for host in ["localhost:7835", "127.0.0.1:7835", "192.168.1.20:7835", "gpu-box:7835", "gpu-box.local:7835", "[::1]:7835"] {
            let origin = format!("http://{}", host);
            assert_eq!(
                p.classify(&headers(&[("host", host), ("origin", &origin)])),
                Caller::SameOrigin,
                "{host}"
            );
        }
    }

    #[test]
    fn dns_rebinding_is_not_same_origin() {
        let p = policy(false);
        let h = headers(&[("host", "rebind.evil.com:7835"), ("origin", "http://rebind.evil.com:7835")]);
        assert_eq!(p.classify(&h), Caller::Forbidden(Some("http://rebind.evil.com:7835".into())));
    }

    #[test]
    fn website_origins_need_a_token() {
        let p = policy(false);
        for origin in ["https://rbee.stream", "http://localhost:7823", "https://staging.rbee.stream"] {
            let h = headers(&[("host", "localhost:7835"), ("origin", origin)]);
            assert_eq!(p.classify(&h), Caller::Website(origin.into()));
            assert!(p.cors_allows(origin));
        }
    }

    #[test]
    fn unknown_origins_are_forbidden() {
        let p = policy(true);
        let h = headers(&[("host", "localhost:7835"), ("origin", "https://evil.example")]);
        assert_eq!(p.classify(&h), Caller::Forbidden(Some("https://evil.example".into())));
        assert!(!p.cors_allows("https://evil.example"));
        assert!(!p.cors_allows("http://localhost:9999"));
    }

    #[test]
    fn tauri_is_a_local_app_and_dev_uis_only_in_debug() {
        let tauri = headers(&[("host", "localhost:7835"), ("origin", "tauri://localhost")]);
        assert_eq!(policy(false).classify(&tauri), Caller::LocalApp);

        let dev_ui = headers(&[("host", "localhost:7835"), ("origin", "http://localhost:7845")]);
        assert_eq!(policy(true).classify(&dev_ui), Caller::LocalApp);
        assert!(matches!(policy(false).classify(&dev_ui), Caller::Forbidden(_)));
    }

    #[test]
    fn pairing_issues_token_and_rotates_code() {
        let auth = AuthState::new("localhost".into(), policy(false), None);
        let code = auth.pairing_code();
        assert_eq!(code.len(), CODE_LEN + 1);

        let token = auth.pair(&code.to_lowercase(), None).ok().expect("pair succeeds");
        assert!(token.starts_with("rbee_"));
        assert!(auth.verify(&token));
        assert!(!auth.verify("rbee_nope"));

        // Code is one-time
        assert_ne!(auth.pairing_code(), code);
        assert!(auth.pair(&code, None).is_err());

        assert!(auth.revoke(&token));
        assert!(!auth.verify(&token));
    }

    #[test]
    fn too_many_wrong_codes_replace_the_code() {
        let auth = AuthState::new("localhost".into(), policy(false), None);
        let code = auth.pairing_code();
        for _ in 0..MAX_FAILED_PAIR_ATTEMPTS {
            assert!(auth.pair("AAAA-AAAA", None).is_err());
        }
        assert_ne!(auth.pairing_code(), code);
    }

    #[test]
    fn tokens_persist_across_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tokens.json");
        let auth = AuthState::new("localhost".into(), policy(false), Some(path.clone()));
        let token = auth.pair(&auth.pairing_code(), None).ok().unwrap();

        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(!saved.contains(&token), "only the hash is stored");

        let restarted = AuthState::new("localhost".into(), policy(false), Some(path));
        assert!(restarted.verify(&token));
    }

    #[test]
    fn protected_paths() {
        assert!(is_protected_path("/v1/jobs"));
        assert!(is_protected_path("/v1/jobs/abc/stream"));
        assert!(is_protected_path("/v1/capabilities"));
        assert!(is_protected_path("/v1/shutdown"));
        assert!(!is_protected_path("/health"));
        assert!(!is_protected_path("/v1/pair"));
        assert!(!is_protected_path("/v1/jobsx"));
        assert!(accepts_query_token(&Method::GET, "/v1/jobs/abc/stream"));
        assert!(!accepts_query_token(&Method::POST, "/v1/jobs"));
    }

    #[test]
    fn strip_port_handles_ipv6() {
        assert_eq!(strip_port("[::1]:7835"), "[::1]");
        assert_eq!(strip_port("localhost:7835"), "localhost");
        assert_eq!(strip_port("localhost"), "localhost");
    }

    #[test]
    fn shared_token_is_required_only_when_configured() {
        let open = AuthState::new("h".into(), policy(false), None).with_shared_token(None);
        assert!(open.shared_token_ok(None));

        let locked = AuthState::new("h".into(), policy(false), None).with_shared_token(Some("s3cret"));
        assert!(locked.shared_token_ok(Some("s3cret")));
        assert!(!locked.shared_token_ok(Some("wrong")));
        assert!(!locked.shared_token_ok(None));
    }
}
