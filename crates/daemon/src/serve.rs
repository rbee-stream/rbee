use crate::access::{frame_ancestors, guard, is_api};
use crate::instance::{AlreadyRuns, Instance};
use crate::{Access, Daemon, Record, Settings, Source};
use anyhow::{Context, Result};
use axum::{
    extract::Request,
    http::{header, HeaderName, Method, StatusCode},
    middleware::from_fn_with_state,
    response::{IntoResponse, Response},
    routing::get,
    serve::ListenerExt,
    Router,
};
use rbee_contract::{ErrorCode, JobError};
use rbee_jobs::{protocol_layer, refusal, Jobs};
use rust_embed::RustEmbed;
use socket2::{SockRef, TcpKeepalive};
use std::future::{Future, IntoFuture};
use std::io::{IsTerminal, Write};
use std::net::SocketAddr;
use std::process::exit as exit_process;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::signal::unix::{signal, SignalKind};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tracing_subscriber::EnvFilter;

/// How long a caller may leave data unconfirmed before its connection counts as lost
#[cfg(target_os = "linux")]
const LOST_AFTER: Duration = Duration::from_secs(30);
const KEEPALIVE: Duration = Duration::from_secs(10);
/// How long a stop waits for open answers after the jobs have ended
const DRAIN: Duration = Duration::from_secs(5);
/// The units in deploy/systemd do not start a daemon again after this one
pub(crate) const EXIT_ALREADY_RUNS: i32 = 4;

/// Writes the log to stderr. `RUST_LOG` chooses what.
pub fn log_to_stderr(source: &Source) -> Result<()> {
    let filter: Option<EnvFilter> = source.parse("RUST_LOG")?;
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .with_env_filter(filter.unwrap_or_else(|| EnvFilter::new("info")))
        // It reports a failed write with eprintln!, which panics when stderr is a file on a full disk.
        .log_internal_errors(false)
        .init();
    Ok(())
}

/// The whole daemon: `routes`, `/health` and the `Page`, behind the access rule
pub fn app<Page: RustEmbed + 'static>(
    routes: Router,
    access: Access,
    version: &'static str,
) -> Router {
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
        ])
        // Lets https://rbee.stream reach http://localhost in Chrome
        .allow_private_network(true)
        .max_age(Duration::from_secs(600));
    routes
        .route("/health", get(|| async { "ok" }))
        .fallback(page::<Page>)
        .layer(from_fn_with_state(access, guard))
        // Outside the access rule, so that a browser can read a refusal and gets an answer to its preflight
        .layer(cors)
        .layer(protocol_layer(version))
}

async fn page<Page: RustEmbed>(request: Request) -> Response {
    let path = request.uri().path();
    if is_api(path) {
        return refusal(&JobError::new(ErrorCode::NotFound, format!("There is no {path} here.")));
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
pub async fn listen(
    daemon: &Daemon,
    source: &Source,
    settings: &Settings,
    version: &str,
) -> Result<Listener> {
    let instance = Instance::lock(&source.state_dir, daemon)?;
    let address = SocketAddr::new(settings.bind, settings.port);
    let port = TcpListener::bind(address).await.with_context(|| {
        format!("Could not listen on {address}. Another port can be set with {}", daemon.port_var)
    })?;
    let record = Record {
        settings: Settings { port: port.local_addr()?.port(), ..settings.clone() },
        version: version.to_string(),
        supervised: source.supervised(),
        log: source.log_place(daemon),
    };
    Ok(Listener { port, instance, record })
}

/// Fires `stopping` at SIGTERM and Ctrl-C.
pub fn stop_on_signals(stopping: CancellationToken) -> Result<()> {
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    tokio::spawn(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
        stopping.cancel();
    });
    Ok(())
}

/// Tells the other programs where the daemon is. Serves until `stopping` fires, and then until the jobs have ended and their readers know. `cleanup` runs together
/// with the end of the jobs. Streams that are not of a job must end by themselves at `stopping`.
pub async fn serve(
    Listener { port, mut instance, record }: Listener,
    app: Router,
    jobs: &Jobs,
    cleanup: impl Future<Output = ()>,
    stopping: CancellationToken,
) -> Result<()> {
    instance.write(&record)?;
    tracing::info!("Listening on {}", record.url());
    let port = port.tap_io(|connection| {
        // Without it a token can wait until a caller far away confirmed the one before.
        if let Err(error) = connection.set_nodelay(true).and_then(|()| notice_lost_callers(connection)) {
            tracing::debug!("Could not set the options of a connection: {error}");
        }
    });
    let server = axum::serve(port, app).with_graceful_shutdown(stopping.clone().cancelled_owned());
    let mut server = tokio::spawn(server.into_future());
    tokio::select! {
        ended = &mut server => return Ok(ended??),
        _ = stopping.cancelled() => tracing::info!("Stopping"),
    }
    tokio::join!(jobs.shutdown(), cleanup);
    match timeout(DRAIN, &mut server).await {
        Ok(ended) => Ok(ended??),
        Err(_) => {
            tracing::warn!("Some callers did not take their answer in time");
            Ok(())
        }
    }
}

/// Without this the stream to a machine that went away stays open, and so does the job that it watches.
fn notice_lost_callers(connection: &TcpStream) -> std::io::Result<()> {
    let socket = SockRef::from(connection);
    #[cfg(target_os = "linux")]
    socket.set_tcp_user_timeout(Some(LOST_AFTER))?;
    socket.set_tcp_keepalive(
        &TcpKeepalive::new().with_time(KEEPALIVE).with_interval(KEEPALIVE).with_retries(3),
    )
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
