mod commands;
mod config_types;
mod content_types;
#[doc(hidden)]
pub mod e2e_support;
mod provider_types;
mod runtime_types;
mod session_end;
mod single_instance;
mod support;
mod update_rescue;
mod window;

use serde::{Deserialize, Serialize};
use tauri::Manager;

// Every `#[tauri::command]` (plus the `__cmd__…`/`__tauri_command_name_…` glue
// the macro generates) must be in scope for `generate_handler!` below. A glob
// keeps this from being a 60-line hand-maintained list that has to be edited
// for every new command.
use commands::*;

use config_types::*;
use content_types::*;
use provider_types::*;
use runtime_types::*;
use window::*;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PathValidationResult {
    exists: bool,
    is_directory: bool,
    is_file: bool,
}

/// One-time app setup: size the main window, open the telemetry store and
/// schedule the splash → main window handoff. Extracted from the builder chain
/// for the same reason as [`on_main_window_event`].
fn setup_app(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    size_main_window_for_display(app);

    if let Ok(data_dir) = app.path().app_data_dir()
        && let Err(err) = support::init_telemetry_store(&data_dir.join("telemetry.db"))
    {
        eprintln!("[Telemetry] Failed to open store: {err}");
    }

    // Abandoned wizard downloads older than 24 h. File work, so off the main thread.
    std::thread::spawn(support::sweep_stale_jar_downloads);

    if let Err(err) = setup_tray(app.handle()) {
        eprintln!("[Tray] Failed to create tray icon: {err}");
    }

    // After the tray: it watches the windows that exist by now.
    session_end::install(app.handle());

    // Updates itself if this release's frontend never boots (release builds only).
    update_rescue::spawn(app.handle().clone());

    let app_handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(8)).await;
        // The frontend normally hands off via `complete_startup`; this is only the
        // fallback for a frontend that never finished booting.
        if STARTUP_COMPLETED.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }

        if let Some(main_window) = app_handle.get_webview_window("main") {
            let _ = main_window.show();
            let _ = main_window.set_focus();
        }

        if let Some(splash_window) = app_handle.get_webview_window("splashscreen") {
            let _ = splash_window.close();
        }
    });

    Ok(())
}

/// Installs a lightweight stderr tracing subscriber so the in-process playit agent's
/// diagnostics (control-server connect / auth / registration) are visible when the
/// app is run from a console (`npm run tauri dev`). Quiet by default — global `warn` plus
/// `info` for the playit crates — and fully overridable via the `RUST_LOG` env var.
fn init_tracing() {
    use tracing_subscriber::EnvFilter;

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("warn,playit_agent_core=info,playit_api_client=info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

pub fn run() {
    init_tracing();
    let context = tauri::generate_context!();
    // Before the builder: a second launch must not touch anything.
    let instance = single_instance::claim_or_exit(&context.config().identifier);
    tauri::Builder::default()
        .manage(RuntimeState::default())
        .on_window_event(on_main_window_event)
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::SIZE
                        | tauri_plugin_window_state::StateFlags::POSITION,
                )
                .build(),
        )
        .setup(move |app| {
            setup_app(app)?;
            let handle = app.handle().clone();
            instance.on_later_launch(move || show_for_later_launch(&handle));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            forward_port_firewall,
            validate_path,
            get_local_ip,
            get_default_gateway,
            get_public_ip,
            get_system_memory_gb,
            detect_java_runtimes,
            download_java_runtime,
            download_server_jar,
            verify_downloaded_jar,
            discard_downloaded_jar_file,
            list_provider_versions,
            resolve_provider_version,
            search_modrinth_projects,
            get_modrinth_project,
            list_modrinth_project_versions,
            get_modrinth_tags,
            install_modrinth_file,
            install_modrinth_modpack,
            install_loader_server,
            initialize_server,
            import_server,
            sync_server_mserve_json,
            repair_server_mserve_json,
            scan_managed_server_config_files,
            read_managed_server_config_file,
            resolve_player_profiles,
            write_managed_server_config_file,
            apply_server_properties,
            set_server_icon,
            get_server_icon,
            read_server_icon_source,
            get_servers_storage,
            get_disk_space,
            read_networks_config,
            write_networks_config,
            read_server_network_file,
            write_server_network_file,
            get_server_network_port,
            set_server_network_port,
            get_default_servers_root_path,
            open_server_folder,
            open_server_path,
            delete_server_item,
            uninstall_server_item,
            export_server_world,
            get_default_export_dir,
            create_server_backup,
            update_server_settings,
            update_server_backup_settings,
            set_server_java_installation,
            set_server_custom_flags,
            restore_server_backup,
            delete_server_backup,
            set_server_backup_locked,
            apply_server_backup_retention,
            preview_server_item_upload,
            upload_server_item,
            start_server,
            get_server_start_command,
            get_auto_ram_plan,
            stop_server,
            sleep_server,
            restart_server,
            force_kill_server,
            run_in_background,
            send_server_command,
            get_online_players,
            get_gamerules,
            ban_player_ip,
            pardon_player_ip,
            get_server_runtime,
            get_server_telemetry_history,
            clear_server_statistics,
            scan_server_contents,
            set_server_item_active,
            delete_server,
            get_playit_status,
            start_playit_claim,
            disconnect_playit_account,
            set_server_tunnel,
            get_server_tunnel,
            set_server_upnp,
            get_server_upnp,
            set_server_rcon,
            get_server_rcon,
            set_server_seamless_wake,
            get_server_seamless_wake,
            get_server_toybox,
            set_server_toybox,
            get_server_toybox_schedules,
            set_server_toybox_schedules,
            start_toybox_timer,
            cancel_toybox_countdown,
            get_toybox_countdowns,
            get_pending_settings,
            discard_pending_settings,
            set_server_sleep_settings,
            set_server_whitelist_join_prompt,
            check_upnp,
            complete_startup,
            confirm_close,
            force_quit,
            stop_servers_for_update,
            resume_after_failed_update
        ])
        .build(context)
        .expect("error while building tauri application")
        .run(|_app_handle, event| {
            // When the main window is destroyed for background mode, the last
            // window closing would normally end the app. Veto that exit so the
            // Rust process (and every running server) stays alive behind the tray
            // icon. A real quit goes through `commands/runtime/quit.rs`, which
            // calls `std::process::exit` and bypasses this guard.
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                api.prevent_exit();
            }
        });
}
