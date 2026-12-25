//! What every program that runs jobs does from its start to its end

use anyhow::Result;
use axum::serve::{ListenerExt, TapIo};
use axum::Router;
use socket2::{SockRef, TcpKeepalive};
use std::future::IntoFuture;
use std::io::{self, IsTerminal};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::signal::unix::{signal, SignalKind};
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use tracing::Subscriber;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};

/// How long a caller may leave data unconfirmed before its connection counts as lost
#[cfg(target_os = "linux")]
const LOST_AFTER: Duration = Duration::from_secs(30);
const KEEPALIVE: Duration = Duration::from_secs(10);
/// How long [`drain`] waits
pub const DRAIN: Duration = Duration::from_secs(5);

/// Writes the log to stderr. `filter` is that of `RUST_LOG`.
pub fn log_to_stderr(filter: Option<EnvFilter>) {
    let filter = filter.unwrap_or_else(|| EnvFilter::new("info"));
    tracing_subscriber::registry().with(filter).with(stderr_layer()).init();
}

/// The part of a log that goes to stderr, for a program that also shows it elsewhere
pub fn stderr_layer<S: Subscriber + for<'a> LookupSpan<'a>>() -> impl Layer<S> {
    // It reports a failed write with eprintln!, which panics when stderr is a file on a full disk.
    let layer = tracing_subscriber::fmt::layer().with_writer(io::stderr).log_internal_errors(false);
    // On a terminal its default stays, which follows NO_COLOR.
    if io::stderr().is_terminal() { layer } else { layer.with_ansi(false) }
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

/// Answers on `port`. A route gets the address of the caller as [`ConnectInfo`](axum::extract::ConnectInfo). After
/// `close` it takes no new connection and ends when the open answers have, see [`drain`].
pub fn serve(port: TcpListener, app: Router, close: CancellationToken) -> JoinHandle<io::Result<()>> {
    let app = app.into_make_service_with_connect_info::<SocketAddr>();
    let server = axum::serve(connections(port), app).with_graceful_shutdown(close.cancelled_owned());
    tokio::spawn(server.into_future())
}

/// Waits until the callers of a server that closes have taken the end of their answers, but not for long.
pub async fn drain(server: &mut JoinHandle<io::Result<()>>) -> Result<()> {
    match timeout(DRAIN, server).await {
        Ok(ended) => Ok(ended??),
        Err(_) => {
            tracing::warn!("Some callers did not take their answer in time");
            Ok(())
        }
    }
}

fn connections(port: TcpListener) -> TapIo<TcpListener, fn(&mut TcpStream)> {
    port.tap_io(|connection| {
        // Without it a token can wait until the caller confirmed the one before.
        if let Err(error) = connection.set_nodelay(true).and_then(|()| notice_lost_callers(connection)) {
            tracing::debug!("Could not set the options of a connection: {error}");
        }
    })
}

/// Without this the stream to a machine that went away stays open, and so does the job that it watches.
fn notice_lost_callers(connection: &TcpStream) -> io::Result<()> {
    let socket = SockRef::from(connection);
    #[cfg(target_os = "linux")]
    socket.set_tcp_user_timeout(Some(LOST_AFTER))?;
    socket.set_tcp_keepalive(
        &TcpKeepalive::new().with_time(KEEPALIVE).with_interval(KEEPALIVE).with_retries(3),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::serve::Listener;

    #[tokio::test]
    async fn a_token_does_not_wait_for_the_one_before() {
        let port = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let _caller = TcpStream::connect(port.local_addr().unwrap()).await.unwrap();
        let (connection, _) = connections(port).accept().await;
        assert!(connection.nodelay().unwrap());
        assert!(SockRef::from(&connection).keepalive().unwrap());
    }
}
