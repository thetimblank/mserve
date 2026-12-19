//! The playit.gg tunnel of one server.

use super::Processes;
use crate::app::support::{
    get_runtime_config, hosting_choice_after_tunnel_toggle, normalize_hosting_choice,
    patch_mserve_json, playit, server_key,
};
use crate::app::{LifecycleState, RuntimeServerConfig, RuntimeState, ServerTunnelInfo};
use std::path::PathBuf;
use tauri::State;

/// Brings up this server's playit tunnel asynchronously (when enabled) so server
/// start isn't blocked on network I/O. Provisions/reuses the tunnel, starts the
/// in-process agent, stores its stop handle on the runtime, and emits
/// `playit-tunnel-state` transitions. If the server is torn down while the tunnel
/// is still coming up, the freshly-started agent is stopped immediately.
pub(super) fn launch_tunnel(
    app: tauri::AppHandle,
    processes: Processes,
    key: String,
    directory: String,
    config: &RuntimeServerConfig,
    server_port: u16,
    generation: u64,
) {
    if !config.tunnel_enabled {
        return;
    }
    let directory_path = PathBuf::from(directory.trim());
    let Some(secret) = playit::read_secret(&app) else {
        playit::emit_tunnel_state(
            &app,
            &directory,
            "error",
            None,
            Some("playit.gg account is not connected.".to_string()),
        );
        return;
    };

    let server_name = directory_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("mserve-server")
        .to_string();
    let stored_id = config.tunnel_id.clone();

    playit::emit_tunnel_state(&app, &directory, "starting", None, None);

    tauri::async_runtime::spawn(async move {
        let progress = {
            let app = app.clone();
            let directory = directory.clone();
            let directory_path = directory_path.clone();
            move |update: playit::TunnelProgress| match update {
                // Save the id the moment the tunnel exists, so a start that times
                // out while playit is still allocating reuses it next time.
                playit::TunnelProgress::Created(id) => {
                    let _ =
                        patch_mserve_json(&directory_path, &[("tunnel_id", serde_json::json!(id))]);
                }
                playit::TunnelProgress::Pending(status) => {
                    playit::emit_tunnel_progress(
                        &app,
                        &directory,
                        "starting",
                        None,
                        None,
                        Some(status),
                    );
                }
            }
        };
        match playit::start_tunnel(secret, server_name, server_port, stored_id, progress).await {
            Ok(handle) => {
                // Attach the stop handle to the runtime — but only if this server is
                // still the same live generation. If it went down (or restarted)
                // during setup, stop the agent we just started.
                let attached = match processes.lock() {
                    Ok(mut guard) => match guard.get_mut(&key) {
                        Some(rt)
                            if rt.generation == generation
                                && rt.child.is_some()
                                && !rt.stop_requested =>
                        {
                            rt.playit_stop = Some(handle.cancel.clone());
                            rt.tunnel_address = Some(handle.address.clone());
                            true
                        }
                        _ => false,
                    },
                    Err(_) => false,
                };

                if !attached {
                    playit::stop_agent(&handle.cancel);
                    playit::emit_tunnel_state(&app, &directory, "offline", None, None);
                    return;
                }

                // Persist the tunnel id + public address so a later start reuses
                // the same tunnel instead of allocating a new one.
                let _ = patch_mserve_json(
                    &directory_path,
                    &[
                        ("tunnel_id", serde_json::json!(handle.tunnel_id)),
                        ("tunnel_address", serde_json::json!(handle.address)),
                    ],
                );
                playit::emit_tunnel_state(&app, &directory, "online", Some(handle.address), None);
            }
            Err(err) => {
                playit::emit_tunnel_state(&app, &directory, "error", None, Some(err));
            }
        }
    });
}

/// Enables or disables public tunneling for a server. The flag is persisted to
/// `mserve.json` (taking effect on the next start), and if the server is already
/// running the tunnel is brought up / torn down live.
#[tauri::command]
pub(in crate::app) fn set_server_tunnel(
    directory: String,
    enabled: bool,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let directory_path = PathBuf::from(directory.trim());
    if !directory_path.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }
    if enabled && !playit::is_claimed(&app) {
        return Err("Connect a playit.gg account before enabling tunneling.".to_string());
    }

    // A tunnel toggle is a new answer to "How will others connect?".
    let mut updates = vec![("tunnel_enabled", serde_json::json!(enabled))];
    if let Ok(config) = get_runtime_config(&directory_path)
        && let Some(choice) = hosting_choice_after_tunnel_toggle(
            config.hosting_choice.as_deref(),
            enabled,
            config.upnp_enabled,
        )
    {
        updates.push(("hosting_choice", serde_json::json!(choice)));
    }
    patch_mserve_json(&directory_path, &updates)?;

    let key = server_key(&directory);
    let processes = state.processes.clone();

    // Snapshot the live state under the lock, then act outside it.
    let action = {
        let mut guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
        match guard.get_mut(&key) {
            Some(runtime) => {
                let running = runtime.child.is_some()
                    && !matches!(
                        runtime.state,
                        LifecycleState::Offline | LifecycleState::Crashed
                    );
                if enabled {
                    if running && runtime.playit_stop.is_none() {
                        Some(("start", runtime.server_port, runtime.generation))
                    } else {
                        None
                    }
                } else if let Some(stop) = runtime.playit_stop.take() {
                    playit::stop_agent(&stop);
                    runtime.tunnel_address = None;
                    Some(("stop", 0, 0))
                } else {
                    None
                }
            }
            None => None,
        }
    };

    match action {
        Some(("start", port, generation)) => {
            let config = get_runtime_config(&directory_path).unwrap_or_default();
            launch_tunnel(app, processes, key, directory, &config, port, generation);
        }
        Some(("stop", _, _)) => {
            playit::emit_tunnel_state(&app, &directory, "offline", None, None);
        }
        _ => {}
    }

    Ok(())
}

/// Returns the current tunnel state for a server (for a freshly-mounted UI).
#[tauri::command]
pub(in crate::app) fn get_server_tunnel(
    directory: String,
    state: State<'_, RuntimeState>,
) -> Result<ServerTunnelInfo, String> {
    let directory_path = PathBuf::from(directory.trim());
    let config = get_runtime_config(&directory_path).unwrap_or_default();
    let enabled = config.tunnel_enabled;

    let key = server_key(&directory);
    let guard = state.processes.lock().map_err(|_| "Runtime lock failed.")?;

    let (address, status) = match guard.get(&key) {
        Some(runtime) if runtime.playit_stop.is_some() => {
            (runtime.tunnel_address.clone(), "online".to_string())
        }
        _ => {
            let status = if enabled { "offline" } else { "disabled" };
            (config.tunnel_address.clone(), status.to_string())
        }
    };

    Ok(ServerTunnelInfo {
        enabled,
        address,
        status,
        hosting_choice: normalize_hosting_choice(config.hosting_choice.as_deref()),
    })
}
