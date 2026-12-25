// Tauri build script; only the desktop app (feature "gui") needs it.
fn main() {
    #[cfg(feature = "gui")]
    tauri_build::build();
}
