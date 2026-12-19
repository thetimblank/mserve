//! The runtime snapshot a freshly mounted UI asks for, and adopting a server mserve did not start.

use super::Processes;
use super::reservation::new_runtime;
use super::start_ports::is_port_claimed;
use crate::app::commands::run_blocking;
use crate::app::support::{
    RconSession, get_runtime_config, next_generation, probe_port, read_rcon_config,
    resolve_listen_ip, resolve_telemetry_target, restore_leftover_server_files, server_key,
    spawn_supervisor,
};
use crate::app::{
    LifecycleState, RuntimeServerConfig, RuntimeState, ServerRuntime, ServerRuntimeSnapshot,
};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::State;

pub(super) fn snapshot_from(runtime: &ServerRuntime) -> ServerRuntimeSnapshot {
    ServerRuntimeSnapshot {
        state: runtime.state,
        pid: runtime.pid,
        started_at: Some(runtime.started_at.to_rfc3339()),
        exit_code: runtime.exit_code,
        stderr_tail: runtime.stderr_tail.iter().cloned().collect(),
        sample: runtime.latest_sample.clone(),
        server_port: Some(runtime.server_port),
    }
}

pub(super) fn offline_snapshot() -> ServerRuntimeSnapshot {
    ServerRuntimeSnapshot {
        state: LifecycleState::Offline,
        pid: None,
        started_at: None,
        exit_code: None,
        stderr_tail: Vec::new(),
        sample: None,
        server_port: None,
    }
}

/// Registers and supervises a server we did not start but found already running
/// (port answering). Lets the UI show it as `running-external` instead of offline.
fn register_external(
    directory: String,
    directory_path: &Path,
    config: &RuntimeServerConfig,
    host: String,
    server_port: u16,
    processes: Processes,
    app: tauri::AppHandle,
) {
    let key = server_key(&directory);
    let generation = next_generation();
    let mut runtime = new_runtime(
        directory,
        &key,
        config,
        host,
        server_port,
        generation,
        LifecycleState::RunningExternal,
    );
    runtime.listen_ip = resolve_listen_ip(directory_path, config.provider_name(), &runtime.host);
    // With RCON off for this server, mserve never connects to it, even when the
    // user turned it back on in server.properties for their own tools.
    if !runtime.is_proxy && config.rcon_enabled() {
        runtime.rcon = read_rcon_config(directory_path)
            .map(|config| RconSession::new(runtime.host.clone(), config));
    }

    {
        let Ok(mut guard) = processes.lock() else {
            return;
        };
        if guard.contains_key(&key) {
            return;
        }
        // Don't adopt a host:port already owned by another managed server (see
        // the guard in `get_server_runtime`); this also closes the race between
        // two concurrent adoption probes for sibling servers sharing a port.
        if is_port_claimed(&guard, runtime.listen_ip, runtime.server_port, &key) {
            return;
        }
        guard.insert(key.clone(), runtime);
    }
    spawn_supervisor(processes, app, key, generation);
}

fn get_server_runtime_blocking(
    directory: String,
    processes: &Processes,
    app: tauri::AppHandle,
) -> Result<ServerRuntimeSnapshot, String> {
    let key = server_key(&directory);
    {
        let guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
        if let Some(runtime) = guard.get(&key) {
            return Ok(snapshot_from(runtime));
        }
    }

    // Untracked: probe for an externally-running server and adopt it if found.
    let directory_path = PathBuf::from(directory.trim());
    if !directory_path.is_dir() {
        return Ok(offline_snapshot());
    }
    // A seamless-wake run mserve never saw end (it crashed or was killed) left
    // the server pointed at an internal port: the first look at the server
    // after mserve starts puts the user's settings back.
    if let Err(err) = restore_leftover_server_files(processes, &key, &directory_path) {
        eprintln!("[Server] Could not put back the port settings seamless wake changed: {err}");
    }
    let config = get_runtime_config(&directory_path).unwrap_or_default();
    let (host, server_port) = resolve_telemetry_target(&config, &directory_path);
    let listen_ip = resolve_listen_ip(&directory_path, config.provider_name(), &host);

    // Guard against false adoption: clean-slate servers all default to port
    // 25565, so a probe of *this* server's port may actually hit a *different*
    // managed server that is running on the same host:port. If another live
    // runtime already owns this address, this server is not the one answering —
    // report it offline rather than adopting another server's identity/stats.
    {
        let guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
        if is_port_claimed(&guard, listen_ip, server_port, &key) {
            return Ok(offline_snapshot());
        }
    }

    if probe_port(&host, server_port, Duration::from_millis(400)) {
        register_external(
            directory,
            &directory_path,
            &config,
            host,
            server_port,
            processes.clone(),
            app,
        );
        return Ok(ServerRuntimeSnapshot {
            state: LifecycleState::RunningExternal,
            pid: None,
            started_at: None,
            exit_code: None,
            stderr_tail: Vec::new(),
            sample: None,
            server_port: Some(server_port),
        });
    }

    Ok(offline_snapshot())
}

#[tauri::command]
pub(in crate::app) async fn get_server_runtime(
    directory: String,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<ServerRuntimeSnapshot, String> {
    let processes = state.processes.clone();
    run_blocking(move || get_server_runtime_blocking(directory, &processes, app)).await
}
