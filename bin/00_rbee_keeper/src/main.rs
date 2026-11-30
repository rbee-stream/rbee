//! rbee-keeper - Thin HTTP client for queen-rbee
//!
//!
//! # CRITICAL ARCHITECTURE PRINCIPLE
//!
//! **rbee-keeper is a THIN HTTP CLIENT that talks to queen-rbee.**
//!
//! ```
//! User → rbee-keeper (CLI) → queen-rbee (HTTP API) → Everything else
//! ```
//!
//! ## What rbee-keeper does:
//! 1. Parse CLI arguments
//! 2. Ensure queen-rbee is running (auto-start if needed)
//! 3. Make HTTP request to queen-rbee
//! 4. Display response to user
//! 5. Cleanup (shutdown queen if we started it)
//!
//! ## What rbee-keeper does NOT do:
//! - ❌ Complex business logic (that's queen-rbee's job)
//! - ❌ SSH to remote nodes (that's queen-rbee's job)
//! - ❌ Orchestration decisions (that's queen-rbee's job)
//! - ❌ Run as a daemon (CLI tool only)
//!
//! Entry point for the happy flow:
//! ```bash
//! rbee-keeper infer "hello" --model HF:author/minillama
//! ```
//!

use rbee_keeper::{cli, handlers, Config};

use anyhow::Result;
use clap::Parser;

// Formatting belongs in narration-core/src/format.rs, not in main.rs
// Use standard tracing compact formatter instead

use cli::{Cli, Commands};
use handlers::{
    handle_hive_jobs, handle_hive_lifecycle, handle_infer, handle_model, handle_queen,
    handle_self_check, handle_status, handle_worker,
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
// - Flow: Desktop entry → ./rbee → xtask rbee → rbee-keeper (no args) → launch_gui()
// - Status: ⚠️ NOT WORKING YET from desktop entry (GUI doesn't appear)
// - Works fine when launched directly: ./rbee
// - Possible issues: Display environment, Wayland/X11, permissions
// - See: DESKTOP_ENTRY.md for debugging
#[cfg(feature = "gui")]
fn launch_gui() {
    use rbee_keeper::tauri_commands::*;
    // Mac compat - Temporarily disabled deep-link plugin
    // use rbee_keeper::protocol::handle_protocol_url;
    // use tauri_plugin_deep_link::DeepLinkExt;

    // Mac compat - Log what we're trying to load
    #[cfg(debug_assertions)]
    eprintln!("🚀 Launching Tauri GUI in DEBUG mode");
    #[cfg(debug_assertions)]
    eprintln!("   Expected dev URL: http://localhost:5173");
    #[cfg(not(debug_assertions))]
    eprintln!("🚀 Launching Tauri GUI in RELEASE mode");

    tauri::Builder::default()
        // Register deep link plugin for rbee:// protocol
        // Mac compat - Temporarily disabled
        // .plugin(tauri_plugin_deep_link::init())
        // Register HTTP plugin for TLS support in fetch/XHR requests
        .plugin(tauri_plugin_http::init())
        .invoke_handler(tauri::generate_handler![
            // Test command for narration
            test_narration,
            // SSH list command
            ssh_list,
            // Get installed hives
            get_installed_hives,
            // SSH config editor
            ssh_open_config,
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
            // Download commands
            model_download,
            worker_download,
            // Compatibility commands removed (incomplete stubs)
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

    let config = Config::load()?;
    let queen_url = config.queen_url();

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
    //   3. Handler constructs Operation and submits to queen
    // ============================================================================

    // Command is now Option, unwrap it here since we checked is_some earlier
    let command = cli.command.expect("Command should be Some if we reach here");

    match command {
        Commands::Status => handle_status(&queen_url).await,
        Commands::SelfCheck => handle_self_check().await,
        Commands::QueenCheck => {
            // Deep narration test through queen job server
            use operations_contract::Operation;
            use rbee_keeper::job_client::submit_and_stream_job;

            submit_and_stream_job(&queen_url, Operation::QueenCheck).await
        }
        Commands::Queen { action } => handle_queen(action, &queen_url).await,
        Commands::Hive { action } => handle_hive_lifecycle(action, &queen_url).await,
        Commands::HiveJobs { hive_id, action } => handle_hive_jobs(hive_id, action).await,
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
            device,
            worker_id,
            stream,
        } => {
            handle_infer(
                hive_id,
                model,
                prompt,
                max_tokens,
                temperature,
                top_p,
                top_k,
                device,
                worker_id,
                stream,
                &queen_url,
            )
            .await
        } // ========================================================================
          // ========================================================================
          // Sync, PackageStatus, Validate, Migrate removed (SSH/remote operations)
    }
}
