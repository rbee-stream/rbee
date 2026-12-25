//! The access rule on the real routes of the queen

use axum::body::{to_bytes, Body};
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::Router;
use queen_rbee::{app, Machines, QueenState};
use rbee_daemon::Settings;
use rbee_jobs::Jobs;
use serde_json::Value;
use std::net::{Ipv4Addr, SocketAddr};
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

type Answer = (StatusCode, HeaderMap, String);

fn settings(token: Option<&str>) -> Settings {
    Settings {
        port: 0,
        bind: Ipv4Addr::LOCALHOST.into(),
        token: token.map(str::to_string),
        allowed_origins: vec!["https://my.example".into()],
        trusted_hosts: vec!["daemon.example".into()],
    }
}

/// The answer to a request with these headers. Host is `localhost:1` when they have none.
async fn ask(app: &Router, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> Answer {
    let mut request = Request::builder().method(method).uri(path).header("content-type", "application/json");
    if !headers.iter().any(|(name, _)| *name == "host") {
        request = request.header("host", "localhost:1");
    }
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let answer = app.clone().oneshot(request.body(Body::from(body.to_string())).unwrap()).await.unwrap();
    let (parts, body) = answer.into_parts();
    // A stream of events has no end.
    let stream = parts.headers.get("content-type").is_some_and(|kind| kind == "text/event-stream");
    let body = if stream { Default::default() } else { to_bytes(body, usize::MAX).await.unwrap() };
    (parts.status, parts.headers, String::from_utf8_lossy(&body).into_owned())
}

/// Status and error code of a refusal
fn refusal((status, _, body): Answer) -> (u16, String) {
    let error = serde_json::from_str::<Value>(&body).unwrap_or_default()["error"].as_str().unwrap_or_default().into();
    (status.as_u16(), error)
}

const SITE: (&str, &str) = ("origin", "https://rbee.stream");
const SECRET: (&str, &str) = ("authorization", "Bearer made-up");

/// All routes, and one that does not exist: the rule comes before the choice of a route
const ROUTES: [(&str, &str); 8] = [
    ("GET", "/v1/state/stream"),
    ("GET", "/v1/models"),
    ("POST", "/v1/mcp"),
    ("POST", "/v1/chat/completions"),
    ("POST", "/v1/jobs"),
    ("GET", "/v1/jobs/none/stream"),
    ("DELETE", "/v1/jobs/none"),
    ("GET", "/v1/anything"),
];
const DATA: &str = "/v1/models";
const MCP: &str = "/v1/mcp";

fn queen(token: Option<&str>) -> Router {
    let machines = Machines::follow(|| Ok(vec![])).unwrap();
    let state = QueenState::new(machines, CancellationToken::new());
    app(&settings(token), state, Jobs::default())
}

#[tokio::test]
async fn with_a_token_no_route_is_open_and_no_header_opens_one() {
    let queen = queen(Some("made-up"));
    let strangers: [&[(&str, &str)]; 6] = [
        &[],
        &[("origin", "tauri://localhost")],
        &[("origin", "http://localhost:1")],
        &[("authorization", "Bearer wrong")],
        &[("authorization", "Basic made-up")],
        &[("sec-fetch-site", "same-origin")],
    ];
    for (method, path) in ROUTES {
        for headers in strangers {
            let answer = ask(&queen, method, path, headers, "").await;
            assert_eq!(refusal(answer), (401, "token_required".into()), "{method} {path} {headers:?}");
        }
        let answer = ask(&queen, method, path, &[SITE], "").await;
        assert_eq!(refusal(answer), (401, "pairing_required".into()), "{method} {path}");
        let answer = ask(&queen, method, path, &[("origin", "https://evil.example"), SECRET], "").await;
        assert_eq!(refusal(answer), (403, "origin_not_allowed".into()), "{method} {path}");
        for headers in [&[SECRET][..], &[SECRET, ("origin", "tauri://localhost")], &[SECRET, SITE]] {
            let (status, ..) = ask(&queen, method, path, headers, "").await;
            // The MCP server also asks where the caller is.
            assert!(!matches!(status.as_u16(), 401 | 403) || path == MCP, "{method} {path} {headers:?}: {status}");
        }
    }
}

#[tokio::test]
async fn without_a_token_only_programs_and_pages_of_this_machine_come_in() {
    let queen = queen(None);
    let app = &queen;
    let get = |headers: &'static [(&str, &str)]| async move { refusal(ask(app, "GET", DATA, headers, "").await) };
    let open: [&[(&str, &str)]; 8] = [
        &[],
        // The other daemon's secret, or any key that a client insists on
        &[SECRET],
        &[("host", "host.docker.internal:7835")],
        &[("host", "192.168.1.5:7835")],
        &[("host", "daemon.example")],
        &[("origin", "tauri://localhost")],
        &[("origin", "http://localhost:1")],
        &[("sec-fetch-site", "none")],
    ];
    for headers in open {
        assert_eq!(get(headers).await.0, 200, "{headers:?}");
    }
    let refused: [(&[(&str, &str)], u16, &str); 9] = [
        (&[("host", "evil.example")], 403, "host_not_allowed"),
        // A website that points its own name at this machine
        (&[("host", "evil.example"), ("origin", "http://evil.example")], 403, "host_not_allowed"),
        (&[("origin", "https://evil.example")], 403, "origin_not_allowed"),
        (&[("origin", "null")], 403, "origin_not_allowed"),
        (&[("origin", "http://tauri.localhost")], 403, "origin_not_allowed"),
        (&[("sec-fetch-site", "cross-site")], 403, "origin_not_allowed"),
        (&[SITE], 401, "pairing_required"),
        (&[("origin", "https://my.example")], 401, "pairing_required"),
        (&[SITE, SECRET], 401, "invalid_token"),
    ];
    for (headers, status, error) in refused {
        assert_eq!(get(headers).await, (status, error.to_string()), "{headers:?}");
    }
}

#[tokio::test]
async fn the_page_is_open_and_only_the_desktop_app_may_frame_it() {
    let queen = queen(Some("made-up"));
    for headers in [&[][..], &[("sec-fetch-site", "cross-site"), ("host", "evil.example")]] {
        let (status, headers, _) = ask(&queen, "GET", "/", headers, "").await;
        assert_eq!(status, 200);
        let policy = headers["content-security-policy"].to_str().unwrap();
        assert!(policy.starts_with("frame-ancestors 'self' tauri://localhost "), "{policy}");
    }
    assert_eq!(ask(&queen, "GET", "/health", &[], "").await.0, 200);
}

#[tokio::test]
async fn an_unknown_route_is_told_as_json() {
    let queen = queen(None);
    let answer = ask(&queen, "POST", "/v1/embeddings", &[], "{}").await;
    assert_eq!(refusal(answer), (404, "not_found".into()));
}

#[tokio::test]
async fn only_programs_on_this_computer_reach_the_mcp_server() {
    let list = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#;
    let accept = ("accept", "application/json, text/event-stream");
    for token in [None, Some("made-up")] {
        let queen = queen(token);
        let from = |address: &str| {
            let address: SocketAddr = address.parse().unwrap();
            queen.clone().layer(axum::Extension(ConnectInfo(address)))
        };
        for (address, headers, expected) in [
            ("127.0.0.1:5", &[][..], 200),
            ("[::1]:5", &[], 200),
            // As a queen that listens on [::] sees it
            ("[::ffff:127.0.0.1]:5", &[], 200),
            ("192.168.1.9:5", &[], 403),
            ("192.168.1.9:5", &[("host", "192.168.1.5:7833")], 403),
            // A proxy on this computer
            ("127.0.0.1:5", &[("host", "daemon.example")], 403),
            ("127.0.0.1:5", &[SITE], 403),
            ("127.0.0.1:5", &[("origin", "https://my.example")], 403),
        ] {
            let headers = [&[SECRET, accept], headers].concat();
            // A website without a token of the queen does not get this far.
            if token.is_none() && headers.iter().any(|(name, _)| *name == "origin") {
                continue;
            }
            let (status, _, body) = ask(&from(address), "POST", MCP, &headers, list).await;
            assert_eq!(status, expected, "{address} {headers:?}: {body}");
        }
    }
    // Nobody told where this one is from.
    let answer = ask(&queen(None), "POST", MCP, &[accept], list).await;
    assert_eq!(refusal(answer), (403, "host_not_allowed".into()));
}
