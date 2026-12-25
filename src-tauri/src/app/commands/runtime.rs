mod console;
mod force_kill;
mod heap;
mod ip_bans;
mod launch_args;
mod quit;
mod relay_start;
mod reservation;
mod snapshot;
mod start;
mod start_ports;
mod stop;
#[cfg(test)]
mod test_support;
mod tunnel;

use super::super::support::{ProxyKind, offline_state_event, server_key, terminate_runtime};
use super::super::{RuntimeServerConfig, RuntimeState, ServerRuntime};
use super::run_blocking;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::State;

pub(in crate::app) use console::*;
pub(in crate::app) use force_kill::*;
pub(in crate::app) use heap::*;
pub(in crate::app) use ip_bans::*;
pub(in crate::app) use quit::*;
pub(in crate::app) use reservation::*;
pub(in crate::app) use snapshot::*;
pub(in crate::app) use start::*;
pub(in crate::app) use stop::*;
pub(in crate::app) use tunnel::*;

const NO_JAVA_ERROR: &str =
    "No Java runtime is available for this server. Open the Java guide to install Java.";

/// Resolves the Java executable to launch with. The per-server pinned override
/// (persisted in mserve.json) wins; otherwise the caller passes the runtime it
/// resolved on the frontend. There is no implicit bare-`java` fallback — an
/// unspecified runtime is an error so we never silently launch an unsupported
/// system Java.
fn resolve_java_executable(
    config: &RuntimeServerConfig,
    java_executable: Option<&str>,
) -> Result<String, String> {
    if let Some(server_java) = config
        .java_installation
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Ok(server_java.to_string());
    }

    if let Some(resolved) = java_executable
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Ok(resolved.to_string());
    }

    Err(NO_JAVA_ERROR.to_string())
}

/// Confirms the resolved executable actually exists before we try to spawn it,
/// turning a cryptic OS spawn error into an actionable message.
fn ensure_java_executable_exists(java_executable: &str) -> Result<(), String> {
    if PathBuf::from(java_executable).is_file() {
        return Ok(());
    }

    Err(format!(
        "Java executable was not found at \"{java_executable}\". Re-detect Java or pick another runtime in settings."
    ))
}

/// True for proxy software (Velocity/BungeeCord/Waterfall), which has no RCON,
/// no in-game TPS, and only answers a status ping.
fn provider_is_proxy(config: &RuntimeServerConfig) -> bool {
    ProxyKind::from_provider_name(config.provider_name()).is_some()
}

/// Console commands that shut a server down, per provider; the first is the one
/// sent for a graceful stop. BungeeCord/Waterfall only know `end`; Velocity's
/// `shutdown` also answers to `end` and `stop`. Bukkit-family servers also run
/// the namespaced `minecraft:stop`; vanilla and modded servers reject it.
/// Mirrored by `isStopCommand` in `src/pages/server/server-utils.ts`.
fn shutdown_commands_for(config: &RuntimeServerConfig) -> &'static [&'static str] {
    let name = config
        .provider
        .as_ref()
        .map(|provider| provider.name.to_lowercase())
        .unwrap_or_default();
    if name.contains("velocity") {
        &["shutdown", "end", "stop"]
    } else if name.contains("bungee") || name.contains("waterfall") {
        &["end"]
    } else if ["paper", "spigot", "purpur", "folia", "bukkit"]
        .iter()
        .any(|family| name.contains(family))
    {
        &["stop", "minecraft:stop"]
    } else {
        &["stop"]
    }
}

fn resolve_server_id(config: &RuntimeServerConfig, key: &str) -> String {
    config
        .id
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| key.to_string())
}

type Processes = Arc<Mutex<HashMap<String, ServerRuntime>>>;

/// Send the app to the background: destroy the main webview window so the
/// WebView2 renderer is fully torn down (freeing its RAM/CPU) while the Rust
/// process — and therefore every supervisor thread and child server process —
/// keeps running. The window is rebuilt on demand from the tray icon.
#[tauri::command]
pub(in crate::app) fn run_in_background(app: tauri::AppHandle) -> Result<(), String> {
    use tauri::Manager;
    if let Some(window) = app.get_webview_window("main") {
        window.destroy().map_err(|err| err.to_string())?;
    }
    Ok(())
}

fn delete_server_blocking(
    directory: &str,
    processes: &Processes,
    app: &tauri::AppHandle,
) -> Result<String, String> {
    let directory_path = PathBuf::from(directory.trim());
    if !directory_path.exists() {
        return Err("Server directory does not exist.".to_string());
    }

    // Take the runtime out first: the graceful shutdown below can take ~5s and
    // must not run with the `processes` lock held.
    let key = server_key(directory);
    let removed = {
        let mut guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
        // A JVM may be spawning in this directory right now; trashing it
        // underneath the spawn would race the start.
        if guard.get(&key).is_some_and(is_start_reservation) {
            return Err("The server is still starting. Stop it before deleting it.".to_string());
        }
        guard.remove(&key)
    };
    if let Some(mut runtime) = removed {
        let _ = terminate_runtime(&mut runtime);
        emit_offline(
            app,
            offline_state_event(runtime.directory.clone(), runtime.server_port),
        );
    }

    trash::delete(&directory_path).map_err(|err| err.to_string())?;
    Ok("Server moved to recycle bin.".to_string())
}

#[tauri::command]
pub(in crate::app) async fn delete_server(
    directory: String,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let processes = state.processes.clone();
    run_blocking(move || delete_server_blocking(&directory, &processes, &app)).await
}

#[cfg(test)]
mod characterization_tests;
