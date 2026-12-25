//! rbee-keeper: the command line, and the desktop app when it is started without a command
//!
//! An inference goes to queen-rbee, which chooses the worker. The operations for models and workers go to the hive of
//! the machine they are for.

use rbee_keeper::{cli, handlers};

use anyhow::Result;
use clap::Parser;
use rbee_contract::{InferRequest, Input, Sampling};

use cli::{Cli, Commands};
use handlers::{
    handle_hive_lifecycle, handle_infer, handle_model, handle_queen, handle_status, handle_worker,
};

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    // With no subcommand, open the desktop app; a CLI-only build prints help instead.
    if cli.command.is_none() {
        #[cfg(feature = "gui")]
        launch_gui();
        #[cfg(not(feature = "gui"))]
        {
            use clap::CommandFactory;
            Cli::command().print_help()?;
        }
        return Ok(());
    }

    handle_command(cli).await
}

// Launch Tauri GUI (synchronous, blocks until window closes)
// Narration events stream to React sidebar via Tauri events
//
// NOTE: Desktop entry integration
// - This function is called when rbee-keeper is launched with no arguments
// - Desktop entry: ~/.local/share/applications/rbee-dev.desktop
// - Flow: Desktop entry → ./rbee → rbee-keeper (no args) → launch_gui()
// - Status: ⚠️ NOT WORKING YET from desktop entry (GUI doesn't appear)
// - Works fine when launched directly: ./rbee
// - Possible issues: Display environment, Wayland/X11, permissions
// - See: DESKTOP_ENTRY.md for debugging
#[cfg(feature = "gui")]
fn launch_gui() {
    use rbee_keeper::tauri_commands::*;

    // Mac compat - Log what we're trying to load
    #[cfg(debug_assertions)]
    eprintln!("🚀 Launching Tauri GUI in DEBUG mode");
    #[cfg(debug_assertions)]
    eprintln!("   Expected dev URL: http://localhost:5173");
    #[cfg(not(debug_assertions))]
    eprintln!("🚀 Launching Tauri GUI in RELEASE mode");

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            // SSH list command
            ssh_list,
            // Get installed hives
            get_installed_hives,
            // SSH config editor
            ssh_open_config,
            // Web page in the system browser
            open_url,
            // Queen lifecycle commands (thin wrappers)
            queen_start,
            queen_stop,
            queen_status,
            queen_install,
            queen_rebuild,
            queen_uninstall,
            // Hive lifecycle commands
            hive_start,
            hive_stop,
            hive_status,
            hive_install,
            hive_uninstall,
            hive_rebuild,
        ])
        .setup(|app| {
            // Initialize tracing with Tauri event streaming
            // Events emitted on "narration" channel for React sidebar
            rbee_keeper::init_gui_tracing(app.handle().clone());

            // Open DevTools in debug mode
            #[cfg(debug_assertions)]
            {
                use tauri::Manager;
                if let Some((_label, window)) = app.webview_windows().iter().next() {
                    window.open_devtools();
                    eprintln!("🔍 DevTools opened");
                }
            }

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

async fn handle_command(cli: Cli) -> Result<()> {
    // ============================================================
    // CLI tracing setup (stderr only)
    // ============================================================
    rbee_keeper::init_cli_tracing();

    // ============================================================================
    // COMMAND ROUTING
    // ============================================================================
    //
    // For each CLI command, delegate to the appropriate handler module.
    // All business logic lives in the handlers/ directory.
    //
    // Pattern:
    //   1. Extract CLI arguments
    //   2. Call handler::handle_xxx()
    //   3. Handler sends it to the queen or to a hive
    // ============================================================================

    // Command is now Option, unwrap it here since we checked is_some earlier
    let command = cli.command.expect("Command should be Some if we reach here");

    match command {
        Commands::Status => handle_status().await,
        Commands::Queen { action } => handle_queen(action).await,
        Commands::Hive { action } => handle_hive_lifecycle(action).await,
        Commands::Worker { hive_id, action } => handle_worker(hive_id, action).await,
        Commands::Model { hive_id, action } => handle_model(hive_id, action).await,
        Commands::Infer {
            hive_id,
            model,
            prompt,
            max_tokens,
            temperature,
            top_p,
            top_k,
            worker_id,
        } => {
            let request = InferRequest {
                model,
                input: Input::Prompt { prompt },
                sampling: Sampling { max_tokens, temperature, top_p, top_k, ..Default::default() },
            };
            handle_infer(request, hive_id, worker_id).await
        } // ========================================================================
          // ========================================================================
          // Sync, PackageStatus, Validate, Migrate removed (SSH/remote operations)
    }
}
