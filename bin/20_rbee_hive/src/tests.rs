//! The access rule and pairing on the real routes of the hive

use super::*;
use axum::body::{to_bytes, Body};
use axum::http::{HeaderMap, Request, StatusCode};
use serde_json::{json, Value};
use std::net::Ipv4Addr;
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
    ("GET", "/v1/capabilities"),
    ("GET", "/v1/state/stream"),
    ("POST", "/v1/jobs"),
    ("GET", "/v1/jobs/none/stream"),
    ("DELETE", "/v1/jobs/none"),
    ("GET", "/v1/pair/code"),
    ("GET", "/v1/pair/"),
    ("GET", "/v1/anything"),
];
const DATA: &str = "/v1/capabilities";

struct Hive {
    app: Router,
    pairing: Arc<Pairing>,
    dir: tempfile::TempDir,
}

fn hive(token: Option<&str>) -> Hive {
    let dir = tempfile::tempdir().unwrap();
    let pairing = Arc::new(Pairing::load(dir.path().join("hive-tokens.json")).unwrap());
    let state = HiveState::in_folder(dir.path());
    let app = app(&settings(token), state, pairing.clone(), Jobs::default(), CancellationToken::new());
    Hive { app, pairing, dir }
}

#[tokio::test]
async fn a_hive_that_stops_gives_no_state_any_more() {
    let dir = tempfile::tempdir().unwrap();
    let pairing = Arc::new(Pairing::load(dir.path().join("hive-tokens.json")).unwrap());
    let stopping = CancellationToken::new();
    let app = app(&settings(None), HiveState::in_folder(dir.path()), pairing, Jobs::default(), stopping.clone());
    assert_eq!(ask(&app, "GET", "/v1/state/stream", &[], "").await.0, 200);
    stopping.cancel();
    let refused = refusal(ask(&app, "GET", "/v1/state/stream", &[], "").await);
    assert_eq!(refused, (503, "unavailable".into()));
}

#[tokio::test]
async fn with_a_token_no_route_is_open_and_no_header_opens_one() {
    let hive = hive(Some("made-up"));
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
            let answer = ask(&hive.app, method, path, headers, "").await;
            assert_eq!(refusal(answer), (401, "token_required".into()), "{method} {path} {headers:?}");
        }
        let answer = ask(&hive.app, method, path, &[SITE], "").await;
        assert_eq!(refusal(answer), (401, "pairing_required".into()), "{method} {path}");
        let answer = ask(&hive.app, method, path, &[("origin", "https://evil.example"), SECRET], "").await;
        assert_eq!(refusal(answer), (403, "origin_not_allowed".into()), "{method} {path}");
        for headers in [&[SECRET][..], &[SECRET, ("origin", "tauri://localhost")], &[SECRET, SITE]] {
            if (path, headers.contains(&SITE)) == ("/v1/pair/code", true) {
                continue;
            }
            let (status, ..) = ask(&hive.app, method, path, headers, "").await;
            assert!(!matches!(status.as_u16(), 401 | 403), "{method} {path} {headers:?}: {status}");
        }
    }
}

#[tokio::test]
async fn without_a_token_only_programs_and_pages_of_this_machine_come_in() {
    let hive = hive(None);
    let app = &hive.app;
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
    let hive = hive(Some("made-up"));
    for headers in [&[][..], &[("sec-fetch-site", "cross-site"), ("host", "evil.example")]] {
        let (status, headers, _) = ask(&hive.app, "GET", "/", headers, "").await;
        assert_eq!(status, 200);
        let policy = headers["content-security-policy"].to_str().unwrap();
        assert!(policy.starts_with("frame-ancestors 'self' tauri://localhost "), "{policy}");
    }
    assert_eq!(ask(&hive.app, "GET", "/health", &[], "").await.0, 200);
}

#[tokio::test]
async fn an_unknown_route_is_told_as_json() {
    let hive = hive(None);
    let answer = ask(&hive.app, "POST", "/v1/embeddings", &[], "{}").await;
    assert_eq!(refusal(answer), (404, "not_found".into()));
}

#[tokio::test]
async fn a_website_pairs_and_then_uses_the_hive() {
    for shared in [None, Some("made-up")] {
        let hive = hive(shared);
        let app = &hive.app;

        // What Chrome asks before a website may send something to this machine
        let preflight = [
            SITE,
            ("access-control-request-method", "POST"),
            ("access-control-request-headers", "authorization,content-type,x-rbee-protocol"),
            ("access-control-request-private-network", "true"),
        ];
        for path in ["/v1/pair", "/v1/jobs"] {
            let (status, headers, _) = ask(app, "OPTIONS", path, &preflight, "").await;
            assert_eq!((status.as_u16(), &headers["access-control-allow-origin"]), (200, &SITE.1.parse().unwrap()));
            assert_eq!(headers["access-control-allow-private-network"], "true");
            let allowed = headers["access-control-allow-headers"].to_str().unwrap();
            for name in ["authorization", "content-type", "x-rbee-protocol"] {
                assert!(allowed.contains(name), "{allowed}");
            }
        }
        let evil = [("origin", "https://evil.example"), preflight[1]];
        assert!(!ask(app, "OPTIONS", "/v1/pair", &evil, "").await.1.contains_key("access-control-allow-origin"));

        let code = json!({"code": hive.pairing.code()}).to_string();
        let answer = ask(app, "POST", "/v1/pair", &evil[..1], &code).await;
        assert_eq!(refusal(answer), (403, "origin_not_allowed".into()));
        let answer = ask(app, "POST", "/v1/pair", &[("host", "evil.example")], &code).await;
        assert_eq!(refusal(answer), (403, "host_not_allowed".into()));
        let answer = ask(app, "POST", "/v1/pair", &[SITE], r#"{"code": "AAAA-AAAA"}"#).await;
        assert_eq!(refusal(answer), (401, "invalid_code".into()));

        // One that can not read the answer must not use up the code.
        let answer = ask(app, "POST", "/v1/pair", &[SITE, ("x-rbee-protocol", "1")], &code).await;
        assert_eq!(refusal(answer), (400, "invalid_request".into()));

        let (status, headers, body) = ask(app, "POST", "/v1/pair", &[SITE], &code).await;
        assert_eq!((status.as_u16(), &headers["access-control-allow-origin"]), (200, &SITE.1.parse().unwrap()));
        assert_eq!(headers["access-control-expose-headers"], "x-rbee-protocol,x-rbee-version");
        let answer: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(answer["hive_id"], json!(rbee_daemon::hostname().unwrap()));
        let token = answer["token"].as_str().unwrap().to_string();
        let bearer = format!("Bearer {token}");
        let paired = [SITE, ("authorization", bearer.as_str())];

        assert_eq!(ask(app, "GET", DATA, &paired, "").await.0, 200);
        assert_eq!(ask(app, "GET", "/v1/state/stream", &paired, "").await.0, 200);
        let through_proxy = [paired[0], paired[1], ("host", "gpu.proxy.example")];
        assert_eq!(ask(app, "GET", DATA, &through_proxy, "").await.0, 200);
        let answer = ask(app, "GET", "/v1/pair/code", &paired, "").await;
        assert_eq!(refusal(answer), (403, "origin_not_allowed".into()));

        let blocked = hive.dir.path().join("hive-tokens.json.tmp");
        std::fs::create_dir(&blocked).unwrap();
        let answer = ask(app, "DELETE", "/v1/pair", &paired, "").await;
        assert!(answer.2.contains("The hive could not save this. Could not write "), "{}", answer.2);
        assert_eq!(refusal(answer), (500, "internal".into()));
        let code = json!({"code": hive.pairing.code()}).to_string();
        assert_eq!(ask(app, "POST", "/v1/pair", &[SITE], &code).await.0, 500);
        std::fs::remove_dir(&blocked).unwrap();

        assert_eq!(ask(app, "DELETE", "/v1/pair", &paired, "").await.0, 204);
        assert_eq!(refusal(ask(app, "GET", DATA, &paired, "").await), (401, "invalid_token".into()));
    }
}
