//! Graceful stop, sleep and restart.

use super::Processes;
use super::reservation::{ADOPTED_SERVER_ERROR, is_adopted, is_start_reservation};
use super::start::start_server_internal;
use crate::app::commands::run_blocking;
use crate::app::support::{
    STOP_LIMIT, emit_system_line, offline_state_event, playit, server_key, state_event,
    stop_request,
};
use crate::app::{LifecycleState, RuntimeState, ServerRuntime, ServerRuntimeStateEvent};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{Emitter, State};

/// Signals a sleeping server's wake listener (or a relayed server's wake relay)
/// to shut down, releasing the port. No-op for a server that has neither.
pub(super) fn stop_sleep_listener(runtime: &mut ServerRuntime) {
    runtime.release_port_holders();
}

/// Tears down a sleeping server's wake listener and the tunnel agent that kept
/// fronting it, returning the offline event to emit once the entry is removed.
pub(in crate::app) fn release_sleeping(runtime: &mut ServerRuntime) -> ServerRuntimeStateEvent {
    stop_sleep_listener(runtime);
    runtime.stop_public_access();
    offline_state_event(runtime.directory.clone(), runtime.server_port)
}

/// Emits an offline lifecycle event plus the matching tunnel-offline event.
pub(in crate::app) fn emit_offline(app: &tauri::AppHandle, event: ServerRuntimeStateEvent) {
    let directory = event.directory.clone();
    let _ = app.emit("server-runtime-state", event);
    playit::emit_tunnel_state(app, &directory, "offline", None, None);
}

/// Flags a runtime as gracefully stopping (idempotent). Already-terminal
/// (offline/crashed) runtimes are left as-is so their state isn't resurrected.
/// A stop overrides a pending sleep request, so the exit lands Offline instead
/// of parking in Sleeping (use `mark_sleeping` to stop into sleep). Repeated
/// requests don't restart the stop limit.
pub(super) fn mark_stopping(runtime: &mut ServerRuntime) {
    runtime.sleep_requested = false;
    runtime.stop_requested = true;
    runtime.stop_requested_at.get_or_insert_with(Instant::now);
    if !matches!(
        runtime.state,
        LifecycleState::Offline | LifecycleState::Crashed
    ) {
        runtime.state = LifecycleState::Stopping;
    }
}

/// Flags a runtime as gracefully stopping into sleep mode: the supervisor reads
/// `sleep_requested` on exit and parks the server in `Sleeping`.
pub(super) fn mark_sleeping(runtime: &mut ServerRuntime) {
    mark_stopping(runtime);
    runtime.sleep_requested = true;
}

/// Marks the runtime stopping, if it is still the same one, and returns the
/// event to report it with.
fn mark_generation_stopping(
    processes: &Processes,
    key: &str,
    generation: u64,
) -> Option<ServerRuntimeStateEvent> {
    let mut guard = processes.lock().ok()?;
    let runtime = guard.get_mut(key)?;
    if runtime.generation != generation {
        return None;
    }
    mark_stopping(runtime);
    Some(state_event(runtime))
}

/// After an out-of-lock RCON shutdown, marks the runtime stopping — if it is still
/// the same runtime — and reports it.
pub(super) fn mark_stopping_if_current(
    processes: &Processes,
    key: &str,
    generation: u64,
    app: &tauri::AppHandle,
) {
    if let Some(event) = mark_generation_stopping(processes, key, generation) {
        let _ = app.emit("server-runtime-state", event);
    }
}

/// What a stop has to tell the UI.
pub(super) enum StopNotice {
    State(ServerRuntimeStateEvent),
    /// The server is gone from the runtime map (its tunnel with it).
    Offline(ServerRuntimeStateEvent),
}

pub(super) fn stop_server_blocking(
    directory: &str,
    processes: &Processes,
    app: &tauri::AppHandle,
) -> Result<String, String> {
    stop_server_with(directory, processes, &|notice| match notice {
        StopNotice::State(event) => {
            let _ = app.emit("server-runtime-state", event);
        }
        StopNotice::Offline(event) => emit_offline(app, event),
    })
}

/// What Stop does, for the button and for quitting: releases a sleeping server,
/// cancels a starting one, or sends the provider's stop command.
pub(super) fn stop_server_with(
    directory: &str,
    processes: &Processes,
    notify: &dyn Fn(StopNotice),
) -> Result<String, String> {
    let key = server_key(directory);
    let mut guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
    let runtime = guard
        .get_mut(&key)
        .ok_or_else(|| "Server is not running.".to_string())?;

    // Stopping a server that is restarting means it stays stopped.
    if let Some(cancel) = &runtime.restart_cancel {
        cancel.store(true, Ordering::Relaxed);
    }

    // A sleeping server has no process — just tear the wake listener down and
    // report it offline (this is "Stop Server").
    if matches!(runtime.state, LifecycleState::Sleeping) {
        let event = release_sleeping(runtime);
        guard.remove(&key);
        drop(guard);
        notify(StopNotice::Offline(event));
        return Ok("Server is no longer sleeping.".to_string());
    }

    // Still spawning: flag the reservation; the start path kills the fresh JVM
    // instead of attaching it.
    if is_start_reservation(runtime) {
        mark_stopping(runtime);
        let event = state_event(runtime);
        drop(guard);
        notify(StopNotice::State(event));
        return Ok("Cancelling the start.".to_string());
    }

    // Prefer stdin for owned servers (output shows in the terminal); fall back to
    // RCON for adopted servers. The supervisor detects exit and emits `offline`.
    if let Some(stop) = stop_request(runtime) {
        mark_stopping(runtime);
        let event = state_event(runtime);
        drop(guard);
        notify(StopNotice::State(event));
        stop.send();
        return Ok("Stopping server.".to_string());
    }

    let Some(rcon) = runtime.rcon.clone() else {
        return Err(
            "mserve didn't start this server and can't reach it over RCON (RCON may be off in its settings). Use Force Kill."
                .to_string(),
        );
    };
    let generation = runtime.generation;
    let command = runtime.shutdown_commands.first().copied().unwrap_or("stop");
    drop(guard);
    let mut connected = false;
    let sent = rcon.run(|client| {
        // Connected: the shutdown is going out. A server that stops quickly can
        // drop the socket before replying, so a missing reply doesn't mean it
        // ignored us.
        connected = true;
        if let Some(event) = mark_generation_stopping(processes, &key, generation) {
            notify(StopNotice::State(event));
        }
        client.command(command)
    });
    match sent {
        Ok(_) => Ok("Stopping server.".to_string()),
        Err(err) if !connected => Err(format!(
            "Could not reach the server over RCON to stop it ({err})."
        )),
        Err(err) => Err(format!(
            "Sent the stop over RCON but got no reply ({err}); the server may still be shutting down."
        )),
    }
}

#[tauri::command]
pub(in crate::app) async fn stop_server(
    directory: String,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let processes = state.processes.clone();
    run_blocking(move || stop_server_blocking(&directory, &processes, &app)).await
}

/// Manually parks an owned, non-proxy, online server in sleep mode right now —
/// the same graceful-stop-into-`Sleeping` path the idle timer takes, except it
/// bypasses the `sleep_enabled` config gate entirely: a manual request always
/// wins. The supervisor classifies the exit via `sleep_requested` and spawns the
/// wake listener exactly as it does for an idle-triggered sleep.
#[tauri::command]
pub(in crate::app) async fn sleep_server(
    directory: String,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let processes = state.processes.clone();
    run_blocking(move || sleep_server_blocking(&directory, &processes, &app)).await
}

fn sleep_server_blocking(
    directory: &str,
    processes: &Processes,
    app: &tauri::AppHandle,
) -> Result<String, String> {
    let key = server_key(directory);
    let mut guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
    let runtime = guard
        .get_mut(&key)
        .ok_or_else(|| "Server is not running.".to_string())?;

    if !matches!(runtime.state, LifecycleState::Online) {
        return Err("Server must be online to sleep.".to_string());
    }
    if runtime.is_proxy {
        return Err("Proxy servers don't support sleep mode.".to_string());
    }
    if runtime.child.is_none() {
        return Err(
            "This server was started outside mserve and can't be put to sleep. Use Stop or Force Kill instead."
                .to_string(),
        );
    }

    mark_sleeping(runtime);
    let event = state_event(runtime);
    let stop = stop_request(runtime);
    drop(guard);
    let _ = app.emit("server-runtime-state", event);
    if let Some(stop) = stop {
        stop.send();
    }

    Ok("Putting server to sleep.".to_string())
}

#[tauri::command]
pub(in crate::app) async fn restart_server(
    directory: String,
    java_executable: Option<String>,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let processes = state.processes.clone();
    run_blocking(move || restart_server_blocking(directory, java_executable, processes, app)).await
}

/// A restart the backend asks for (a Toybox schedule or countdown): the Restart
/// button's path, with the Java the run was started with.
pub(in crate::app) fn restart_server_from_backend(
    directory: &str,
    processes: &Processes,
    app: &tauri::AppHandle,
) -> Result<String, String> {
    let java_executable = processes
        .lock()
        .map_err(|_| "Runtime lock failed.")?
        .get(&server_key(directory))
        .and_then(|runtime| runtime.java_executable.clone());
    restart_server_blocking(
        directory.to_string(),
        java_executable,
        processes.clone(),
        app.clone(),
    )
}

/// How long a restart waits for the old process. The supervisor force kills it
/// at [`STOP_LIMIT`], so this only runs out if that didn't work.
const RESTART_WAIT: Duration = STOP_LIMIT.saturating_add(Duration::from_secs(30));

/// Waits until the run being restarted has no process left, or `give_up_after`
/// has passed (the start then refuses, so two JVMs never share a world). False
/// when Stop or Force Kill called the restart off. Either way the run can be
/// restarted again afterwards.
fn wait_for_stopped_run(
    processes: &Processes,
    key: &str,
    cancelled: &Arc<AtomicBool>,
    give_up_after: Duration,
) -> bool {
    let started = Instant::now();
    loop {
        let Ok(mut guard) = processes.lock() else {
            return !cancelled.load(Ordering::Relaxed);
        };
        let done = guard.get(key).is_none_or(|rt| rt.child.is_none());
        if done || started.elapsed() >= give_up_after {
            if let Some(runtime) = guard.get_mut(key)
                && runtime
                    .restart_cancel
                    .as_ref()
                    .is_some_and(|waiting| Arc::ptr_eq(waiting, cancelled))
            {
                runtime.restart_cancel = None;
            }
            return !cancelled.load(Ordering::Relaxed);
        }
        drop(guard);
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn restart_server_blocking(
    directory: String,
    java_executable: Option<String>,
    processes: Processes,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let key = server_key(&directory);

    let cancelled = Arc::new(AtomicBool::new(false));
    let stopping = {
        let mut guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
        match guard.get_mut(&key) {
            Some(runtime) if is_adopted(runtime) => {
                return Err(ADOPTED_SERVER_ERROR.to_string());
            }
            Some(runtime) if runtime.child.is_some() => {
                // One restart waits at a time.
                if runtime.restart_cancel.is_some() {
                    return Ok("Restarting server.".to_string());
                }
                runtime.restart_cancel = Some(cancelled.clone());
                mark_stopping(runtime);
                Some((state_event(runtime), stop_request(runtime)))
            }
            _ => None,
        }
    };
    if let Some((event, stop)) = stopping {
        let _ = app.emit("server-runtime-state", event);
        if let Some(stop) = stop {
            stop.send();
        }
    }

    // Wait for the old process to exit, then start fresh, off the command thread.
    std::thread::spawn(move || {
        if !wait_for_stopped_run(&processes, &key, &cancelled, RESTART_WAIT) {
            emit_system_line(&app, &directory, "The restart was called off.");
            return;
        }
        if let Err(err) =
            start_server_internal(directory.clone(), java_executable, processes, app.clone())
        {
            emit_system_line(&app, &directory, format!("Restart failed: {err}"));
        }
    });

    Ok("Restarting server.".to_string())
}

#[cfg(test)]
mod tests {
    use super::super::test_support::runtime_with_exited_child;
    use super::*;
    use std::sync::Mutex;

    /// A run whose process the supervisor hasn't let go of yet.
    fn running() -> Processes {
        Arc::new(Mutex::new(
            [("a".to_string(), runtime_with_exited_child())]
                .into_iter()
                .collect(),
        ))
    }

    #[test]
    fn a_restart_waits_until_the_old_process_is_gone() {
        let processes = running();
        let supervisor = std::thread::spawn({
            let processes = processes.clone();
            move || {
                std::thread::sleep(Duration::from_millis(600));
                processes.lock().unwrap().remove("a");
            }
        });
        let started = Instant::now();

        let start = wait_for_stopped_run(
            &processes,
            "a",
            &Arc::new(AtomicBool::new(false)),
            RESTART_WAIT,
        );

        assert!(start);
        assert!(started.elapsed() >= Duration::from_millis(600));
        assert!(RESTART_WAIT > STOP_LIMIT);
        supervisor.join().unwrap();
    }

    #[test]
    fn a_restart_called_off_does_not_start() {
        let processes = running();
        processes.lock().unwrap().remove("a");

        let start = wait_for_stopped_run(
            &processes,
            "a",
            &Arc::new(AtomicBool::new(true)),
            RESTART_WAIT,
        );

        assert!(!start);
    }

    #[test]
    fn stop_calls_off_a_waiting_restart() {
        let processes = running();
        let cancelled = Arc::new(AtomicBool::new(false));
        processes
            .lock()
            .unwrap()
            .get_mut("a")
            .unwrap()
            .restart_cancel = Some(cancelled.clone());

        // Called off whether or not the stop itself gets through.
        let _ = stop_server_with("a", &processes, &|_| {});

        assert!(cancelled.load(Ordering::Relaxed));
    }

    #[test]
    fn a_restart_that_gave_up_can_be_asked_for_again() {
        let processes = running();
        let cancelled = Arc::new(AtomicBool::new(false));
        processes
            .lock()
            .unwrap()
            .get_mut("a")
            .unwrap()
            .restart_cancel = Some(cancelled.clone());

        wait_for_stopped_run(&processes, "a", &cancelled, Duration::ZERO);

        assert!(processes.lock().unwrap()["a"].restart_cancel.is_none());
    }
}
