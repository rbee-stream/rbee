//! The commands of the desktop app's window. Those for daemons do the same as the command line.

use rbee_daemon::machines::LOCALHOST;
use rbee_daemon::{Status, QUEEN};
use serde::Serialize;
use std::process::ExitCode;

use crate::cli::{HiveLifecycleAction, QueenAction};
use crate::handlers::{handle_hive_lifecycle, handle_queen};
use crate::target::Target;
use crate::{daemon, hives};

/// A machine on the list of the queen
#[derive(Debug, Serialize, specta::Type)]
pub struct ListedMachine {
    pub name: String,
    /// Address of its hive. `None` for this machine when its hive does not run
    pub url: Option<String>,
}

#[derive(Debug, Serialize, specta::Type)]
pub struct DaemonStatus {
    pub is_installed: bool,
    pub is_running: bool,
}

/// `None` is for a daemon whose program is not there.
impl From<Option<Status>> for DaemonStatus {
    fn from(status: Option<Status>) -> Self {
        Self { is_installed: status.is_some(), is_running: matches!(status, Some(Status::Running { .. })) }
    }
}

fn message(error: anyhow::Error) -> String {
    format!("{error:#}")
}

#[tauri::command]
#[specta::specta]
pub async fn machine_list() -> Result<Vec<ListedMachine>, String> {
    let machines = hives::machines().map_err(message)?;
    Ok(machines.into_iter().map(|machine| ListedMachine { name: machine.name, url: machine.url }).collect())
}

/// The names in the ssh configuration. No machine is contacted for this.
#[tauri::command]
#[specta::specta]
pub async fn ssh_hosts() -> Result<Vec<String>, String> {
    crate::ssh_hosts::ssh_hosts().map_err(message)
}

#[tauri::command]
#[specta::specta]
pub async fn queen_status() -> Result<DaemonStatus, String> {
    let status = daemon::status(&QUEEN, LOCALHOST, &Target::Local).await;
    status.map(DaemonStatus::from).map_err(message)
}

#[tauri::command]
#[specta::specta]
pub async fn queen_start() -> Result<(), String> {
    told(handle_queen(QueenAction::Start).await)
}

#[tauri::command]
#[specta::specta]
pub async fn queen_stop() -> Result<(), String> {
    told(handle_queen(QueenAction::Stop).await)
}

#[tauri::command]
#[specta::specta]
pub async fn hive_status(name: String) -> Result<DaemonStatus, String> {
    hives::status_of(&name).await.map(DaemonStatus::from).map_err(message)
}

#[tauri::command]
#[specta::specta]
pub async fn hive_start(name: String) -> Result<(), String> {
    told(handle_hive_lifecycle(HiveLifecycleAction::Start { name }).await)
}

#[tauri::command]
#[specta::specta]
pub async fn hive_stop(name: String) -> Result<(), String> {
    told(handle_hive_lifecycle(HiveLifecycleAction::Stop { name }).await)
}

#[tauri::command]
#[specta::specta]
pub async fn hive_install(name: String) -> Result<(), String> {
    told(handle_hive_lifecycle(HiveLifecycleAction::Install { name, binary: None }).await)
}

#[tauri::command]
#[specta::specta]
pub async fn hive_uninstall(name: String) -> Result<(), String> {
    told(handle_hive_lifecycle(HiveLifecycleAction::Uninstall { name }).await)
}

/// The outcome of a command, whose error also goes to the window's list of messages
fn told(outcome: anyhow::Result<ExitCode>) -> Result<(), String> {
    outcome.map(drop).map_err(message).inspect_err(|error| tracing::error!("{error}"))
}

/// Open SSH config file in default text editor
/// Opens ~/.ssh/config with system default editor
#[tauri::command]
#[specta::specta]
pub async fn ssh_open_config() -> Result<String, String> {
    use std::process::Command;

    tracing::info!("Opening SSH config in default editor");

    let home =
        std::env::var("HOME").map_err(|_| "HOME environment variable not set".to_string())?;
    let ssh_config_path = std::path::PathBuf::from(home).join(".ssh/config");

    // Create .ssh directory if it doesn't exist
    if let Some(parent) = ssh_config_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create .ssh directory: {}", e))?;
    }

    // Create empty config file if it doesn't exist
    if !ssh_config_path.exists() {
        std::fs::write(&ssh_config_path, "")
            .map_err(|e| format!("Failed to create SSH config file: {}", e))?;
    }

    // Open with default editor (xdg-open on Linux, open on macOS, notepad on Windows)
    #[cfg(target_os = "linux")]
    let status = Command::new("xdg-open")
        .arg(&ssh_config_path)
        .spawn()
        .map_err(|e| format!("Failed to open editor: {}", e))?;

    #[cfg(target_os = "macos")]
    let status = Command::new("open")
        .arg(&ssh_config_path)
        .spawn()
        .map_err(|e| format!("Failed to open editor: {}", e))?;

    #[cfg(target_os = "windows")]
    let status = Command::new("notepad.exe")
        .arg(&ssh_config_path)
        .spawn()
        .map_err(|e| format!("Failed to open editor: {}", e))?;

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    return Err("Unsupported operating system".to_string());

    drop(status); // Don't wait for editor to close

    Ok(format!("Opened SSH config: {}", ssh_config_path.display()))
}

/// Open a web page in the system browser
#[tauri::command]
#[specta::specta]
pub async fn open_url(url: String) -> Result<(), String> {
    use tokio::process::Command;

    // The system opener also starts files and programs, so only web pages pass
    if !url.starts_with("https://") {
        return Err(format!("Not an https:// address: {}", url));
    }

    #[cfg(target_os = "macos")]
    let mut command = Command::new("open");

    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = Command::new("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler");
        command
    };

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut command = Command::new("xdg-open");

    command.arg(&url).spawn().map_err(|e| format!("Failed to open the browser: {}", e))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracing_init::NarrationEvent;
    use specta_typescript::Typescript;
    use tauri_specta::{collect_commands, Builder};

    #[tokio::test]
    async fn open_url_refuses_anything_but_https() {
        for url in ["http://rbee.stream", "file:///etc/passwd", "/bin/sh", "-h", ""] {
            assert!(open_url(url.to_string()).await.is_err(), "{url:?} was accepted");
        }
    }

    /// Writes the types for the window. NarrationEvent is no return type of a command, so it is named.
    #[test]
    fn export_typescript_bindings() {
        let builder = Builder::<tauri::Wry>::new()
            .commands(collect_commands![
                machine_list,
                ssh_hosts,
                ssh_open_config,
                open_url,
                queen_status,
                queen_start,
                queen_stop,
                hive_status,
                hive_start,
                hive_stop,
                hive_install,
                hive_uninstall,
            ])
            .typ::<NarrationEvent>();
        builder
            .export(Typescript::default(), "ui/src/generated/bindings.ts")
            .expect("Failed to export typescript bindings");
    }
}
