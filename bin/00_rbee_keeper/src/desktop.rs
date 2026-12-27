//! The window of the desktop app: the commands that its page calls, and the log that it shows

use rbee_daemon::{Address, Status};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri_specta::{collect_commands, collect_events, Builder, Event};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};
use tracing_subscriber::util::SubscriberInitExt;

use rbee_control::hives::{self, ListedMachine};
use crate::queen;

/// The commands and events of the window. The bindings for its page are made from the same list.
fn window() -> Builder<tauri::Wry> {
    Builder::new()
        .commands(collect_commands![
            queen_status,
            queen_start,
            queen_stop,
            queen_page,
            machine_list,
            ssh_hosts,
            hive_status,
            hive_start,
            hive_stop,
            hive_restart,
            hive_install,
            hive_uninstall,
            hive_page,
            hive_pairing_code,
            open_url,
        ])
        .events(collect_events![LogLine])
}

/// Open the window. Returns when it is closed.
pub(crate) fn run() -> anyhow::Result<()> {
    let filter = crate::log_filter("info")?;
    let window = window();
    tauri::Builder::default()
        .invoke_handler(window.invoke_handler())
        .setup(move |app| {
            window.mount_events(app)?;
            let app = app.handle().clone();
            tracing_subscriber::registry()
                .with(filter)
                .with(rbee_jobs::stderr_layer())
                // There is nobody to show it to when it fails.
                .with(LogLayer(move |line: LogLine| drop(line.emit(&app))))
                .init();
            Ok(())
        })
        .run(tauri::generate_context!())?;
    Ok(())
}

/// A line of the log
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type, Event)]
struct LogLine {
    /// Milliseconds since 1970
    time: u64,
    /// "ERROR", "WARN", "INFO", "DEBUG" or "TRACE"
    level: String,
    /// The part of the program that it is from
    target: String,
    text: String,
}

/// Gives each event of the log to a function.
struct LogLayer<F>(F);

impl<S: tracing::Subscriber, F: Fn(LogLine) + 'static> Layer<S> for LogLayer<F> {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        let mut message = Message::default();
        event.record(&mut message);
        let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let metadata = event.metadata();
        (self.0)(LogLine {
            time: time.as_millis() as u64,
            level: metadata.level().to_string(),
            target: metadata.target().to_string(),
            text: message.0,
        });
    }
}

#[derive(Default)]
struct Message(String);

impl tracing::field::Visit for Message {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
enum ServiceState {
    Running,
    Starting,
    Stopped,
}

impl From<Status> for ServiceState {
    fn from(status: Status) -> Self {
        match status {
            Status::Running { .. } => Self::Running,
            Status::Starting { .. } => Self::Starting,
            Status::Stopped => Self::Stopped,
        }
    }
}

/// Where the web page of a queen or hive is, and what its requests must show
#[derive(Serialize, specta::Type)]
struct Page {
    url: String,
    token: Option<String>,
}

impl From<Address> for Page {
    fn from(Address { url, token }: Address) -> Self {
        Self { url, token }
    }
}

fn message(error: anyhow::Error) -> String {
    format!("{error:#}")
}

/// The outcome of something that the user asked for. An error goes to the log too, where it stays.
fn done_with<T>(outcome: anyhow::Result<T>) -> Result<T, String> {
    outcome.map_err(message).inspect_err(|error| tracing::error!("{error}"))
}

fn done<T>(outcome: anyhow::Result<T>) -> Result<(), String> {
    done_with(outcome).map(drop)
}

fn tell(text: &str) {
    tracing::info!("{text}");
}

#[tauri::command]
async fn queen_status() -> Result<ServiceState, String> {
    queen::status().await.map(ServiceState::from).map_err(message)
}

#[tauri::command]
async fn queen_start() -> Result<(), String> {
    done(queen::start(&mut tell).await)
}

#[tauri::command]
async fn queen_stop() -> Result<(), String> {
    done(queen::stop(&mut tell).await)
}

#[tauri::command]
async fn queen_page() -> Result<Page, String> {
    queen::address().map(Page::from).map_err(message)
}

/// The machines whose hives the queen uses, of which this one is always one. Asks none of them.
#[tauri::command]
async fn machine_list() -> Result<Vec<ListedMachine>, String> {
    hives::list().map_err(message)
}

/// The names in the ssh configuration of machines that are not on the list. Asks none of them.
#[tauri::command]
async fn ssh_hosts() -> Result<Vec<String>, String> {
    hives::unlisted_hosts().map_err(message)
}

#[tauri::command]
async fn hive_status(name: String) -> Result<ServiceState, String> {
    hives::status(&name).await.map(ServiceState::from).map_err(message)
}

#[tauri::command]
async fn hive_start(name: String) -> Result<(), String> {
    done(hives::start(&name, &mut tell).await)
}

#[tauri::command]
async fn hive_stop(name: String) -> Result<(), String> {
    done(hives::stop(&name, &mut tell).await)
}

#[tauri::command]
async fn hive_restart(name: String) -> Result<(), String> {
    done(hives::restart(&name, &mut tell).await)
}

/// Install a hive and let it run, which puts its machine on the list.
#[tauri::command]
async fn hive_install(name: String) -> Result<(), String> {
    done(hives::install_and_start(&name, None, &mut tell).await)
}

#[tauri::command]
async fn hive_uninstall(name: String) -> Result<(), String> {
    let left = done_with(hives::uninstall(&name, &mut tell).await)?;
    if !left.is_empty() {
        tell(&format!("These stay on '{name}'. Remove them there when you do not need them: {}", left.join(", ")));
    }
    Ok(())
}

#[tauri::command]
async fn hive_page(name: String) -> Result<Page, String> {
    hives::address(&name).map(Page::from).map_err(message)
}

/// The code with which a browser can use a hive
#[tauri::command]
async fn hive_pairing_code(name: String) -> Result<String, String> {
    done_with(hives::pairing_code(&name).await)
}

/// Open a web page in the browser of the system.
#[tauri::command]
async fn open_url(url: String) -> Result<(), String> {
    done(open(&url).await)
}

async fn open(url: &str) -> anyhow::Result<()> {
    // The opener of the system also starts files and programs, so only web pages pass.
    if !url.starts_with("https://") {
        anyhow::bail!("Not an https:// address: {url}");
    }
    let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let status = tokio::process::Command::new(opener).arg(url).status().await;
    let status = status.map_err(|error| anyhow::anyhow!("Could not run {opener}: {error}"))?;
    if !status.success() {
        anyhow::bail!("{opener} could not open {url} ({status})");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use specta_typescript::Typescript;
    use tauri_specta::ErrorHandlingMode;
    use std::sync::{Arc, Mutex};

    #[tokio::test]
    async fn only_web_pages_are_opened() {
        for url in ["http://rbee.stream", "file:///etc/passwd", "/bin/sh", "-h", ""] {
            assert!(open(url).await.unwrap_err().to_string().starts_with("Not an https"), "{url:?}");
        }
    }

    #[test]
    fn an_event_is_one_line_of_the_log() {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let seen = lines.clone();
        let layer = LogLayer(move |line| seen.lock().unwrap().push(line));
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), || {
            tracing::warn!(port = 1, "hive '{}' is \"up\"", "pc");
        });
        let [line] = &lines.lock().unwrap()[..] else { panic!("not one line") };
        assert_eq!((line.level.as_str(), line.text.as_str()), ("WARN", "hive 'pc' is \"up\""));
        assert_eq!(line.target, module_path!());
        assert!(line.time > 1_700_000_000_000);
    }

    /// After a change: UPDATE_BINDINGS=1 cargo test -p rbee-keeper
    #[test]
    fn the_bindings_are_current() {
        let folder = tempfile::tempdir().unwrap();
        let written = folder.path().join("bindings.ts");
        let window = window().error_handling(ErrorHandlingMode::Result);
        let window = window.dangerously_cast_bigints_to_number().disable_serde_phases();
        // What each command answers. The page needs a name for it.
        let result = r#"export type Result<T, E> = { status: "ok"; data: T } | { status: "error"; error: E };"#;
        window.export(Typescript::default().with_raw(result), &written).unwrap();
        let bindings = std::fs::read_to_string(written).unwrap();
        crate::check_file("ui/src/generated/bindings.ts", &bindings);
    }
}
