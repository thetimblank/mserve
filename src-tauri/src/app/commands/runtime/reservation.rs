//! The runtime entry a start reserves, and what may replace an existing one.

use super::start::default_sleep_motd;
use super::{Processes, provider_is_proxy, resolve_server_id, shutdown_commands_for};
use crate::app::support::{
    ALL_INTERFACES, infer_provider_version, offline_state_event, remove_if_current,
};
use crate::app::{LifecycleState, RuntimeServerConfig, ServerRuntime, TpsCommandState};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};
use tauri::Emitter;

/// A runtime record for `config` with no process attached: the start path
/// reserves the key with one of these and fills the child in once it spawned;
/// adoption keeps it process-less.
pub(in crate::app) fn new_runtime(
    directory: String,
    key: &str,
    config: &RuntimeServerConfig,
    host: String,
    server_port: u16,
    generation: u64,
    state: LifecycleState,
) -> ServerRuntime {
    ServerRuntime {
        directory,
        child: None,
        stdin: None,
        pid: None,
        started_at: chrono::Utc::now(),
        state,
        exit_code: None,
        stderr_tail: VecDeque::new(),
        rcon: None,
        host,
        listen_ip: ALL_INTERFACES,
        server_port,
        is_proxy: provider_is_proxy(config),
        shutdown_commands: shutdown_commands_for(config),
        server_id: resolve_server_id(config, key),
        configured_ram: config.ram,
        provider_version: infer_provider_version(config),
        tps_state: TpsCommandState::Unknown,
        latest_sample: None,
        generation,
        stop_requested: false,
        stop_requested_at: None,
        playit_stop: None,
        tunnel_address: None,
        java_executable: None,
        auto_restart: false,
        ever_online: false,
        force_killed: false,
        sleep_enabled: false,
        sleep_idle_minutes: 15,
        sleep_motd: default_sleep_motd(),
        sleep_requested: false,
        sleep_stop: None,
        upnp_stop: None,
        upnp_address: None,
        upnp_error: None,
    }
}

/// A start in progress: the key is claimed (see `start_server_internal`) but the
/// JVM isn't attached yet. `Stopping` means a stop/force-kill cancelled it.
pub(super) fn is_start_reservation(runtime: &ServerRuntime) -> bool {
    runtime.child.is_none()
        && runtime.pid.is_none()
        && runtime.java_executable.is_some()
        && matches!(
            runtime.state,
            LifecycleState::Starting | LifecycleState::Stopping
        )
}

/// A server mserve found running but didn't spawn: owned runtimes (including
/// start reservations and sleeping servers) always record their Java executable.
pub(super) fn is_adopted(runtime: &ServerRuntime) -> bool {
    runtime.child.is_none() && runtime.java_executable.is_none()
}

pub(super) const ADOPTED_SERVER_ERROR: &str = "This server was started outside mserve. Stop it there (or use Force Kill) before starting it from mserve.";

/// Whether a start may replace the key's `existing` entry. On success, returns
/// the port a sleeping server's wake listener holds (the start must wait for it).
pub(super) fn check_start_over_existing(
    existing: &mut ServerRuntime,
) -> Result<Option<u16>, String> {
    if is_start_reservation(existing) {
        return Err("Server is already starting.".to_string());
    }
    // A child that has exited is still the supervisor's to reap: only it emits
    // the terminal event, runs the on-close backup and releases the pid from
    // the app's lifetime, and replacing the entry would make it quit without.
    match existing.child.as_mut().map(|child| child.try_wait()) {
        Some(Ok(None)) => return Err("Server is already running.".to_string()),
        Some(Ok(Some(_))) => {
            return Err("Server is still shutting down. Try again in a moment.".to_string());
        }
        _ => {}
    }
    if is_adopted(existing) {
        return Err(ADOPTED_SERVER_ERROR.to_string());
    }
    if matches!(existing.state, LifecycleState::Sleeping) {
        return Ok(Some(existing.server_port));
    }
    Ok(None)
}

/// How long a start waits for a supervisor to reap its exiting child. The
/// supervisor polls every 5s while online, plus its probe time.
pub(super) const REAP_WAIT: Duration = Duration::from_secs(8);

/// Waits (lock released between polls) while the key's child has exited, or
/// was force killed, but its supervisor hasn't reaped it yet. Force Kill marks
/// the server offline in the UI as soon as the kill is sent, so a Start right
/// after it lands here instead of failing with "still shutting down".
pub(super) fn wait_for_supervisor_reap(processes: &Processes, key: &str, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        let reaping = processes.lock().is_ok_and(|mut guard| {
            guard.get_mut(key).is_some_and(|runtime| {
                let force_killed = runtime.force_killed;
                runtime
                    .child
                    .as_mut()
                    .is_some_and(|child| force_killed || matches!(child.try_wait(), Ok(Some(_))))
            })
        });
        if !reaping || Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Directories of the servers whose process mserve owns (or is spawning), i.e.
/// the ones a real quit kills. Sleeping servers have no process (just a wake
/// listener) and adopted servers aren't mserve's to kill, so neither counts
/// toward the close warning.
pub(in crate::app) fn owned_running_server_directories(
    processes: &HashMap<String, ServerRuntime>,
) -> Vec<String> {
    processes
        .values()
        .filter(|r| r.child.is_some() || is_start_reservation(r))
        .map(|r| r.directory.clone())
        .collect()
}

/// Drops a failed start's reservation (only while it is still ours) and reports
/// the server offline — unless a newer runtime has taken the key since.
pub(super) fn release_reservation(
    processes: &Processes,
    key: &str,
    generation: u64,
    directory: &str,
    server_port: u16,
    app: &tauri::AppHandle,
) {
    let removed = remove_if_current(processes, key, generation).is_some();
    let replaced = processes.lock().is_ok_and(|guard| guard.contains_key(key));
    if removed || !replaced {
        let _ = app.emit(
            "server-runtime-state",
            offline_state_event(directory.to_string(), server_port),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::Processes;
    use super::super::test_support::runtime_with_exited_child;
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn start_refuses_an_exited_child_its_supervisor_has_not_reaped() {
        // Regression (BUG-021): the start reaped the dead child and replaced the
        // entry, so the old supervisor quit on the generation mismatch and its
        // terminal handling (event, on-close backup, releasing the pid from the
        // app's lifetime on Linux) never ran.
        let mut runtime = runtime_with_exited_child();

        let error = check_start_over_existing(&mut runtime).unwrap_err();
        assert!(error.contains("still shutting down"), "{error}");
        assert!(
            !error.contains('\u{2014}'),
            "no em dash in UI copy: {error}"
        );
        // Left for its supervisor to finish.
        assert!(runtime.child.is_some());
        assert!(runtime.pid.is_some());
    }

    #[test]
    fn start_waits_for_the_supervisor_to_reap_an_exited_child() {
        // BUG-021: Force Kill shows the server offline before the supervisor
        // reaps it, so a Start right after waits for the reap instead of failing.
        let processes: Processes = Arc::new(Mutex::new(HashMap::from([(
            "a".to_string(),
            runtime_with_exited_child(),
        )])));
        let supervisor = {
            let processes = processes.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                processes.lock().unwrap().remove("a");
            })
        };

        let started = Instant::now();
        wait_for_supervisor_reap(&processes, "a", Duration::from_secs(30));
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(!processes.lock().unwrap().contains_key("a"));
        supervisor.join().unwrap();

        // A reap that never comes gives up after the timeout.
        processes
            .lock()
            .unwrap()
            .insert("a".to_string(), runtime_with_exited_child());
        wait_for_supervisor_reap(&processes, "a", Duration::from_millis(200));
        assert!(processes.lock().unwrap()["a"].child.is_some());
    }
}
