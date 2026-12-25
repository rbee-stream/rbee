use crate::access::{frame_ancestors, guard, is_api};
use crate::instance::{AlreadyRuns, Instance};
use crate::{Access, Daemon, Record, Settings, Source, VERSION};
use anyhow::{Context, Result};
use axum::{
    extract::Request,
    http::{header, HeaderName, Method, StatusCode},
    middleware::from_fn_with_state,
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use rbee_contract::{ErrorCode, JobError, PROTOCOL_HEADER, VERSION_HEADER};
use rbee_jobs::{protocol_layer, refusal, Jobs};
use rust_embed::RustEmbed;
use std::future::Future;
use std::io::Write;
use std::net::SocketAddr;
use std::process::exit as exit_process;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tower_http::cors::{AllowOrigin, CorsLayer};

/// The units in deploy/systemd do not start a daemon again after this one
pub(crate) const EXIT_ALREADY_RUNS: i32 = 4;

/// The whole daemon: `routes`, `/health` and the `Page`, behind the access rule
pub fn app<Page: RustEmbed + 'static>(routes: Router, access: Access) -> Router {
    let cors = access.clone();
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(move |origin, _| cors.cors_allows(origin)))
        .allow_methods([Method::GET, Method::POST, Method::DELETE, Method::OPTIONS])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::ACCEPT,
            header::CACHE_CONTROL,
            HeaderName::from_static("last-event-id"),
            HeaderName::from_static(PROTOCOL_HEADER),
        ])
        .expose_headers([PROTOCOL_HEADER, VERSION_HEADER].map(HeaderName::from_static))
        // Lets https://rbee.stream reach http://localhost in Chrome
        .allow_private_network(true)
        .max_age(Duration::from_secs(600));
    routes
        .route("/health", get(|| async { "ok" }))
        .fallback(page::<Page>)
        .layer(from_fn_with_state(access, guard))
        // Outside the access rule, so that a browser can read a refusal and gets an answer to its preflight
        .layer(cors)
        .layer(protocol_layer())
}

async fn page<Page: RustEmbed>(request: Request) -> Response {
    let path = request.uri().path();
    if is_api(path) {
        return refusal(JobError::new(ErrorCode::NotFound, format!("There is no {path} here.")));
    }
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return (StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, "GET, HEAD")]).into_response();
    }
    let path = path.trim_start_matches('/');
    // The page itself reads any other path.
    let file = Page::get(path).map(|file| (path, file));
    let Some((name, file)) = file.or_else(|| Some(("index.html", Page::get("index.html")?))) else {
        return (StatusCode::NOT_FOUND, "This program was built without its page.").into_response();
    };
    let mime = mime_guess::from_path(name).first_or_octet_stream();
    let headers = [
        (header::CONTENT_TYPE, mime.as_ref().to_string()),
        (header::CONTENT_SECURITY_POLICY, frame_ancestors()),
    ];
    (headers, file.data).into_response()
}

/// The port of a daemon, and its claim to be the one of this account
pub struct Listener {
    port: TcpListener,
    instance: Instance,
    record: Record,
}

/// Claims to be the daemon of this account, and listens. Callers wait until [`serve`].
pub async fn listen(daemon: &'static Daemon, source: &Source, settings: &Settings) -> Result<Listener> {
    let instance = Instance::lock(&source.state_dir, daemon)?;
    let address = SocketAddr::new(settings.bind, settings.port);
    let port = TcpListener::bind(address).await.with_context(|| {
        format!("Could not listen on {address}. Another port can be set with {}", daemon.port_var)
    })?;
    let in_file = || Settings::read(daemon, &source.clone().without_environment(), None).ok().map(Box::new);
    let record = Record {
        settings: Settings { port: port.local_addr()?.port(), ..settings.clone() },
        in_file: source.supervised().then(in_file).flatten(),
        others: source.others(daemon),
        version: VERSION.to_string(),
        supervised: source.supervised(),
        log: source.log_place(daemon),
    };
    Ok(Listener { port, instance, record })
}

/// Tells the other programs where the daemon is. Serves until `stopping` fires, and then until the jobs have ended and
/// their readers know. `cleanup` runs together with the end of the jobs. New connections are taken all that time, so
/// streams that are not of a job must end by themselves at `stopping` and be refused after it.
pub async fn serve(
    Listener { port, mut instance, record }: Listener,
    app: Router,
    jobs: &Jobs,
    cleanup: impl Future<Output = ()>,
    stopping: CancellationToken,
) -> Result<()> {
    instance.write(&record)?;
    tracing::info!("Listening on {}", record.url());
    // Not `stopping`: a server without connections would end at once, and with it the daemon before its shutdown.
    let close = CancellationToken::new();
    let mut server = rbee_jobs::serve(port, app, close.clone());
    tokio::select! {
        ended = &mut server => return Ok(ended??),
        _ = stopping.cancelled() => tracing::info!("Stopping"),
    }
    tokio::join!(jobs.shutdown(), cleanup);
    close.cancel();
    rbee_jobs::drain(&mut server).await
}

/// Ends the process with the code in `result`, or the one for its error. A blocking task that still runs can not hold
/// it up.
pub fn exit(result: Result<i32>) -> ! {
    let error = match result {
        Ok(code) => exit_process(code),
        Err(error) => error,
    };
    let _ = writeln!(std::io::stderr(), "Error: {error:#}");
    exit_process(if error.is::<AlreadyRuns>() { EXIT_ALREADY_RUNS } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HIVE;
    use std::collections::HashMap;

    #[tokio::test]
    async fn a_stop_without_connections_never_skips_the_cleanup() {
        for _ in 0..30 {
            let home = tempfile::tempdir().unwrap();
            let env = [("HOME", home.path().to_str().unwrap()), ("HIVE_PORT", "0")];
            let env = HashMap::from(env.map(|(name, value)| (name.to_string(), value.to_string())));
            let source = Source::read(&HIVE, env).unwrap();
            let listener = listen(&HIVE, &source, &Settings::read(&HIVE, &source, None).unwrap()).await.unwrap();
            let (jobs, stopping, mut cleaned) = (Jobs::default(), CancellationToken::new(), false);
            let cleanup = async { cleaned = true };
            let mut daemon = Box::pin(serve(listener, Router::new(), &jobs, cleanup, stopping.clone()));
            tokio::select! {
                biased;
                _ = &mut daemon => panic!("it ended before the stop"),
                () = tokio::task::yield_now() => stopping.cancel(),
            }
            // As on a busy machine: all that can end by itself has ended before the daemon goes on.
            for _ in 0..20 {
                tokio::task::yield_now().await;
            }
            daemon.await.unwrap();
            assert!(cleaned);
        }
    }
}
