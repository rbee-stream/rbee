//! Consolidated tracing initialization for rbee-keeper
//!
//! Different behavior for CLI vs GUI modes

use serde::{Deserialize, Serialize};
#[cfg(feature = "gui")]
use tauri::Emitter; // Required for app_handle.emit() in Tauri v2
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter, Layer};

/// Narration event payload for Tauri frontend
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "gui", derive(specta::Type))]
pub struct NarrationEvent {
    pub level: String,
    pub message: String,
    pub timestamp: String,
    pub action: Option<String>,
}

/// Initialize tracing for CLI mode (stderr only)
pub fn init_cli_tracing() {
    let stderr_layer = StderrNarrationLayer;
    
    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .with(stderr_layer)
        .init();
}

/// Initialize tracing for GUI mode (stderr + Tauri events)
///
/// Dual output - stderr for debugging + Tauri events for React sidebar
#[cfg(feature = "gui")]
pub fn init_gui_tracing(app_handle: tauri::AppHandle) {
    // Layer 1: stderr output
    let stderr_layer = StderrNarrationLayer;

    // Layer 2: Tauri event emitter for React sidebar
    let tauri_layer = TauriNarrationLayer::new(app_handle);

    // Combine layers
    // Check if tracing is already initialized
    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .with(stderr_layer)
        .with(tauri_layer)
        .try_init()
        .expect("Failed to initialize GUI tracing - already initialized?");
}

/// Prints the message of each event to stderr
struct StderrNarrationLayer;

impl<S> Layer<S> for StderrNarrationLayer
where
    S: tracing::Subscriber,
    S: for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        eprintln!("{}", EventVisitor::of(event).message);
    }
}

/// Custom tracing layer that emits narration events to Tauri frontend
#[cfg(feature = "gui")]
struct TauriNarrationLayer {
    app_handle: tauri::AppHandle,
}

#[cfg(feature = "gui")]
impl TauriNarrationLayer {
    fn new(app_handle: tauri::AppHandle) -> Self {
        Self { app_handle }
    }
}

#[cfg(feature = "gui")]
impl<S> Layer<S> for TauriNarrationLayer
where
    S: tracing::Subscriber,
    S: for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        let EventVisitor { message, action } = EventVisitor::of(event);
        let payload = NarrationEvent {
            level: event.metadata().level().to_string(),
            message,
            timestamp: chrono::Utc::now().to_rfc3339(),
            action,
        };

        // Emit to Tauri frontend (non-blocking, ignore errors)
        // Tauri v2 uses emit() instead of emit_all()
        // Requires core:event:allow-listen permission in tauri.conf.json
        let _ = self.app_handle.emit("narration", &payload);
    }
}

/// Collects what is shown of a tracing event
#[derive(Default)]
struct EventVisitor {
    message: String,
    action: Option<String>,
}

impl EventVisitor {
    fn of(event: &tracing::Event<'_>) -> Self {
        let mut visitor = Self::default();
        event.record(&mut visitor);
        visitor
    }
}

impl tracing::field::Visit for EventVisitor {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        self.record_str(field, &format!("{value:?}"));
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        match field.name() {
            "message" => self.message = value.to_string(),
            "action" => self.action = Some(value.to_string()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    struct Collect(Arc<Mutex<Vec<(String, Option<String>)>>>);

    impl<S: tracing::Subscriber> Layer<S> for Collect {
        fn on_event(&self, event: &tracing::Event<'_>, _ctx: tracing_subscriber::layer::Context<'_, S>) {
            let EventVisitor { message, action } = EventVisitor::of(event);
            self.0.lock().unwrap().push((message, action));
        }
    }

    #[test]
    fn events_show_their_message_and_action() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        tracing::subscriber::with_default(tracing_subscriber::registry().with(Collect(seen.clone())), || {
            tracing::info!("hive '{}' is \"up\"", "pc");
            tracing::info!(action = "start", port = 1, "starting");
        });
        let expected = [("hive 'pc' is \"up\"".to_string(), None), ("starting".into(), Some("start".into()))];
        assert_eq!(*seen.lock().unwrap(), expected);
    }
}
