//! Who may call a daemon.
//!
//! - Pages and `/health` are open: they hold no data.
//! - `/v1/pair` asks no token, but refuses pages of unknown origins.
//! - Any other route under `/v1` is closed. A website must be on the list of origins and send a token. All others
//!   (programs, the daemon's own page, the desktop app) send the token when the daemon has one. When it has none, the
//!   name in Host must be one of this machine, so that a website can not reach the daemon by pointing its own name
//!   at it (DNS rebinding).
//!
//! No header opens a daemon that has a token: every program can send any Origin.

use crate::{Daemon, Settings, HIVE};
use axum::{
    extract::{Request, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use rbee_jobs::{bearer, same_secret};
use serde_json::json;
use std::collections::HashSet;
use std::net::IpAddr;
use std::sync::Arc;

/// rbee.stream and its dev server (frontend/packages/shared-config/src/ports.ts)
const WEBSITES: [&str; 5] = [
    "https://rbee.stream",
    "https://www.rbee.stream",
    "http://localhost:7823",
    "http://127.0.0.1:7823",
    "http://[::1]:7823",
];

/// The window of the desktop app on Linux and macOS, and on Windows
const APP: [&str; 3] = ["tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"];

/// The dev server of the desktop app's window, which tauri.conf.json opens
const APP_DEV: &str = "http://localhost:7843";

/// The dev servers of the desktop app, the queen page and the hive page
const DEV_PORTS: [u16; 3] = [7843, 7844, 7845];

/// Names by which a container reaches the machine it runs on
const CONTAINER_HOSTS: [&str; 2] = ["host.docker.internal", "host.containers.internal"];

/// The name of this machine
pub fn hostname() -> Option<String> {
    nix::unistd::gethostname().ok()?.into_string().ok()
}

/// The access rule of one daemon
#[derive(Clone)]
pub struct Access(Arc<Rule>);

struct Rule {
    daemon: &'static Daemon,
    token: Option<String>,
    websites: HashSet<String>,
    apps: HashSet<String>,
    hosts: HashSet<String>,
    /// From the settings, for the message that tells how to add one
    trusted_hosts: Vec<String>,
    paired: Box<dyn Fn(&str) -> bool + Send + Sync>,
}

enum Caller {
    Website(String),
    /// A program, the daemon's own page or the desktop app
    Local,
}

/// Why a request is refused
#[derive(Debug, PartialEq)]
enum Refusal {
    Origin(String),
    OtherSite,
    Host(String),
    TokenRequired,
    PairingRequired,
    InvalidToken,
}

impl Access {
    /// `paired` tells whether a token is one that the daemon gave to a browser.
    pub fn new(
        daemon: &'static Daemon,
        settings: &Settings,
        paired: impl Fn(&str) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self::with_hostname(daemon, settings, hostname(), paired)
    }

    fn with_hostname(
        daemon: &'static Daemon,
        settings: &Settings,
        hostname: Option<String>,
        paired: impl Fn(&str) -> bool + Send + Sync + 'static,
    ) -> Self {
        let mut websites: HashSet<String> = WEBSITES.map(String::from).into();
        websites.extend(settings.allowed_origins.iter().cloned());
        let mut apps: HashSet<String> = APP.map(String::from).into();
        if cfg!(debug_assertions) {
            apps.extend(DEV_PORTS.iter().flat_map(|port| {
                ["localhost", "127.0.0.1", "[::1]"].map(|host| format!("http://{host}:{port}"))
            }));
        }
        let mut hosts: HashSet<String> = CONTAINER_HOSTS.map(String::from).into();
        hosts.insert("localhost".into());
        if let Some(name) = hostname.map(|name| name.to_ascii_lowercase()) {
            hosts.extend([format!("{name}.local"), name]);
        }
        hosts.extend(settings.trusted_hosts.iter().map(|host| without_port(host).to_string()));
        Self(Arc::new(Rule {
            daemon,
            token: settings.token.clone(),
            websites,
            apps,
            hosts,
            trusted_hosts: settings.trusted_hosts.clone(),
            paired: Box::new(paired),
        }))
    }

    /// Whether a browser may show the answers to a page of this origin
    pub(crate) fn cors_allows(&self, origin: &HeaderValue) -> bool {
        let origin = origin.to_str().unwrap_or_default();
        self.0.websites.contains(origin) || self.0.apps.contains(origin)
    }

    /// The rule for `/v1/pair`: no token, but no page of an unknown origin
    pub fn check_origin(&self, headers: &HeaderMap) -> Result<(), Response> {
        let check = || match self.caller(headers)? {
            Caller::Website(_) => Ok(()),
            Caller::Local => self.check_local(headers),
        };
        check().map_err(|refusal| self.refuse(refusal))
    }

    /// For routes that are never for a website, whatever token it sends
    pub fn refuse_websites(&self, headers: &HeaderMap) -> Result<(), Response> {
        match self.caller(headers) {
            Ok(Caller::Local) => Ok(()),
            Ok(Caller::Website(origin)) => Err(self.refuse(Refusal::Origin(origin))),
            Err(refusal) => Err(self.refuse(refusal)),
        }
    }

    fn caller(&self, headers: &HeaderMap) -> Result<Caller, Refusal> {
        let Some(origin) = headers.get(header::ORIGIN) else { return Ok(Caller::Local) };
        let origin = String::from_utf8_lossy(origin.as_bytes()).to_ascii_lowercase();
        if self.0.websites.contains(&origin) {
            return Ok(Caller::Website(origin));
        }
        let own_page = origin.split_once("://").is_some_and(|(_, host)| Some(host) == host_of(headers).as_deref());
        if own_page || self.0.apps.contains(&origin) {
            return Ok(Caller::Local);
        }
        Err(Refusal::Origin(origin))
    }

    /// The checks that a browser can not get around, for a caller that is not a website and shows no token
    fn check_local(&self, headers: &HeaderMap) -> Result<(), Refusal> {
        let host = host_of(headers).unwrap_or_default();
        let name = without_port(&host);
        let address = name.trim_start_matches('[').trim_end_matches(']');
        let known = address.parse::<IpAddr>().is_ok() || self.0.hosts.contains(name);
        if !known {
            return Err(Refusal::Host(name.to_string()));
        }
        // Without an Origin a browser still tells that another site asks, as for an image.
        let site = headers.get("sec-fetch-site").map(HeaderValue::as_bytes);
        if !headers.contains_key(header::ORIGIN) && matches!(site, Some(b"cross-site" | b"same-site")) {
            return Err(Refusal::OtherSite);
        }
        Ok(())
    }

    fn check(&self, headers: &HeaderMap, token: Option<&str>) -> Result<(), Refusal> {
        let Rule { token: shared, paired, .. } = &*self.0;
        let valid = |token: &str| {
            shared.as_deref().is_some_and(|shared| same_secret(shared, token)) || paired(token)
        };
        match (self.caller(headers)?, token) {
            (Caller::Website(_), None) => Err(Refusal::PairingRequired),
            (Caller::Website(_), Some(token)) if !valid(token) => Err(Refusal::InvalidToken),
            (Caller::Website(_), Some(_)) => Ok(()),
            (Caller::Local, _) if shared.is_none() => self.check_local(headers),
            (Caller::Local, Some(token)) if valid(token) => Ok(()),
            (Caller::Local, _) => Err(Refusal::TokenRequired),
        }
    }

    fn refuse(&self, refusal: Refusal) -> Response {
        let Daemon { name, token_var, .. } = self.0.daemon;
        let pairs = *self.0.daemon == HIVE;
        let (status, error, message) = match refusal {
            Refusal::Origin(origin) => (
                StatusCode::FORBIDDEN,
                "origin_not_allowed",
                format!("Origin {origin} may not use this {name}. Add it to RBEE_ALLOWED_ORIGINS to allow it."),
            ),
            Refusal::OtherSite => (
                StatusCode::FORBIDDEN,
                "origin_not_allowed",
                format!("Another website may not use this {name}."),
            ),
            Refusal::Host(host) => (
                StatusCode::FORBIDDEN,
                "host_not_allowed",
                format!(
                    "This {name} does not know the name '{host}'. If it is yours, set RBEE_TRUSTED_HOSTS={}",
                    [&self.0.trusted_hosts[..], &[host.clone()]].concat().join(",")
                ),
            ),
            Refusal::TokenRequired => (
                StatusCode::UNAUTHORIZED,
                "token_required",
                format!("This {name} requires {token_var} as a bearer token."),
            ),
            Refusal::PairingRequired if pairs => (
                StatusCode::UNAUTHORIZED,
                "pairing_required",
                format!("Pair this browser with the {name} first (POST /v1/pair)."),
            ),
            Refusal::PairingRequired => (
                StatusCode::UNAUTHORIZED,
                "pairing_required",
                format!("A website must send {token_var} to this {name} as a bearer token."),
            ),
            Refusal::InvalidToken if pairs => (
                StatusCode::UNAUTHORIZED,
                "invalid_token",
                "This browser's pairing token is not valid. Pair again.".into(),
            ),
            Refusal::InvalidToken => (
                StatusCode::UNAUTHORIZED,
                "invalid_token",
                format!("The bearer token is not the {token_var} of this {name}."),
            ),
        };
        let mut answer = (status, Json(json!({"error": error, "message": message}))).into_response();
        if status == StatusCode::UNAUTHORIZED {
            answer.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        answer
    }
}

pub(crate) fn is_api(path: &str) -> bool {
    path == "/v1" || path.starts_with("/v1/")
}

/// Goes around all routes, so that none can be left out of the rule.
pub(crate) async fn guard(State(access): State<Access>, request: Request, next: Next) -> Response {
    let path = request.uri().path();
    if is_api(path) && path != "/v1/pair" {
        let query_token = token_in_query(&request);
        let token = bearer(request.headers()).or(query_token.as_deref());
        if let Err(refusal) = access.check(request.headers(), token) {
            return access.refuse(refusal);
        }
    }
    next.run(request).await
}

/// `?token=` on the stream of a job, because a browser's EventSource can not send headers
fn token_in_query(request: &Request) -> Option<String> {
    let path = request.uri().path();
    let is_stream = path.starts_with("/v1/jobs/") && path.ends_with("/stream");
    if request.method() != Method::GET || !is_stream {
        return None;
    }
    url::form_urlencoded::parse(request.uri().query()?.as_bytes())
        .find(|(name, _)| name == "token")
        .map(|(_, token)| token.into_owned())
}

/// What may show the pages in a frame, besides the page itself: the desktop app
pub(crate) fn frame_ancestors() -> String {
    format!("frame-ancestors 'self' {} {APP_DEV}", APP.join(" "))
}

fn host_of(headers: &HeaderMap) -> Option<String> {
    Some(headers.get(header::HOST)?.to_str().ok()?.to_ascii_lowercase())
}

fn without_port(host: &str) -> &str {
    match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) && !name.is_empty() => {
            // The last part of a bare IPv6 address is not a port.
            if name.contains(':') && !name.ends_with(']') { host } else { name }
        }
        _ => host,
    }
}
