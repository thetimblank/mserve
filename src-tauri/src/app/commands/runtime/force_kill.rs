//! Force-killing one server, or all of them when a quit gives up on waiting.

use super::Processes;
use super::reservation::{is_adopted, is_start_reservation};
use super::stop::{emit_offline, mark_stopping, release_sleeping, stop_sleep_listener};
use crate::app::commands::run_blocking;
use crate::app::support::{
    kill_child_process_group, kill_process_tree, offline_state_event, pid_listening_on_port,
    remove_if_current, server_key, state_event,
};
use crate::app::{LifecycleState, RuntimeState, ServerRuntime};
use std::sync::atomic::Ordering;
use tauri::{Emitter, State};

/// Kills the process mserve owns and returns the message to show; `None` when
/// there is no owned process. One that already exited had its chance to save, so
/// it isn't marked force-killed and the supervisor finishes it as usual.
fn force_kill_child(runtime: &mut ServerRuntime) -> Option<&'static str> {
    let child = runtime.child.as_mut()?;
    if matches!(child.try_wait(), Ok(Some(_))) {
        return Some("Server process had already exited.");
    }
    runtime.force_killed = true;
    kill_child_process_group(child);
    let _ = child.kill();
    Some("Server process was force killed.")
}

fn force_kill_server_blocking(
    directory: &str,
    processes: &Processes,
    app: &tauri::AppHandle,
) -> Result<String, String> {
    let key = server_key(directory);

    // Owned child: kill it directly; the supervisor reports the exit.
    let (directory, server_port, generation) = {
        let mut guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
        let Some(runtime) = guard.get_mut(&key) else {
            return Ok("No running server process found.".to_string());
        };
        // Sleeping: mserve itself holds the port with the wake listener. Never
        // fall through to the port-kill path (it would target mserve's own PID).
        if matches!(runtime.state, LifecycleState::Sleeping) {
            let event = release_sleeping(runtime);
            guard.remove(&key);
            drop(guard);
            emit_offline(app, event);
            return Ok("Server is no longer sleeping.".to_string());
        }
        // Killed by the user: a restart that is waiting for this run is off.
        if let Some(cancel) = &runtime.restart_cancel {
            cancel.store(true, Ordering::Relaxed);
        }
        mark_stopping(runtime);
        let event = state_event(runtime);
        // Still spawning: the start path kills the JVM when it sees the flag.
        // (Never port-kill here: during a wake the port may still be mserve's.)
        if is_start_reservation(runtime) {
            drop(guard);
            let _ = app.emit("server-runtime-state", event);
            return Ok("Start cancelled.".to_string());
        }
        if let Some(message) = force_kill_child(runtime) {
            drop(guard);
            let _ = app.emit("server-runtime-state", event);
            return Ok(message.to_string());
        }
        (
            runtime.directory.clone(),
            runtime.server_port,
            runtime.generation,
        )
    };

    // Adopted (externally started) server: we hold no process handle, so kill
    // whatever is actually listening on its port. If nothing is, the process is
    // already gone. Either way the runtime record is stale — drop it and tell
    // the UI the server is offline (the supervisor exits once the entry is gone).
    let result = match pid_listening_on_port(server_port) {
        Some(pid) => kill_process_tree(pid)
            .map(|()| format!("Force killed external server process (PID {pid})."))
            .map_err(|err| format!("Could not kill external server process (PID {pid}): {err}")),
        None => Ok("Server process no longer exists. Cleared its runtime state.".to_string()),
    };

    // Only clear the record we acted on; a start may have replaced it meanwhile.
    if remove_if_current(processes, &key, generation).is_some() {
        emit_offline(app, offline_state_event(directory, server_port));
    }

    result
}

#[tauri::command]
pub(in crate::app) async fn force_kill_server(
    directory: String,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let processes = state.processes.clone();
    run_blocking(move || force_kill_server_blocking(&directory, &processes, &app)).await
}

/// Kills every server mserve owns without letting it save, and lets go of the
/// ports and public access mserve holds for them. Adopted servers are left alone.
pub(super) fn kill_owned_servers(processes: &Processes) {
    let Ok(mut guard) = processes.lock() else {
        return;
    };
    for runtime in guard.values_mut() {
        if is_adopted(runtime) {
            continue;
        }
        // Nothing runs behind a sleeping server: marked as stopping it would
        // read as a start to cancel.
        if runtime.state != LifecycleState::Sleeping {
            mark_stopping(runtime);
        }
        // Release any wake listener so its port is freed on shutdown.
        stop_sleep_listener(runtime);
        runtime.stop_public_access();
        force_kill_child(runtime);
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::runtime_with_exited_child;
    use super::*;
    use crate::app::support::isolate_in_own_process_group;
    use std::process::Stdio;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    #[test]
    fn force_kill_leaves_an_already_exited_child_to_its_supervisor() {
        // Regression (BUG-051): an exit the supervisor hadn't polled yet was
        // marked as a force-kill, which skipped the on-close backup.
        let mut runtime = runtime_with_exited_child();
        let message = force_kill_child(&mut runtime).unwrap();
        assert!(!runtime.force_killed);
        assert!(message.contains("already exited"), "{message}");
        // Left for its supervisor to finish.
        assert!(runtime.child.is_some());
        assert!(runtime.pid.is_some());

        // A second Force Kill doesn't undo a real one.
        runtime.force_killed = true;
        force_kill_child(&mut runtime);
        assert!(runtime.force_killed);
    }

    #[test]
    fn force_kill_ends_a_running_child_and_marks_the_runtime() {
        #[cfg(windows)]
        let mut command = std::process::Command::new("ping");
        #[cfg(windows)]
        command.args(["-n", "60", "127.0.0.1"]);
        #[cfg(not(windows))]
        let mut command = std::process::Command::new("sleep");
        #[cfg(not(windows))]
        command.arg("60");
        command.stdout(Stdio::null());
        isolate_in_own_process_group(&mut command);

        let mut runtime = runtime_with_exited_child();
        runtime.child = Some(command.spawn().expect("spawn a long-lived process"));
        force_kill_child(&mut runtime);
        assert!(runtime.force_killed);
        let status = runtime.child.as_mut().unwrap().wait().unwrap();
        assert!(!status.success());

        runtime.child = None;
        assert!(force_kill_child(&mut runtime).is_none());
    }

    #[test]
    fn killing_owned_servers_leaves_a_sleeping_one_asleep() {
        let mut runtime = runtime_with_exited_child();
        runtime.child = None;
        runtime.pid = None;
        runtime.state = LifecycleState::Sleeping;
        let listener = Arc::new(AtomicBool::new(false));
        runtime.sleep_stop = Some(listener.clone());
        let processes: Processes = Arc::new(Mutex::new(
            [("a".to_string(), runtime)].into_iter().collect(),
        ));

        kill_owned_servers(&processes);

        assert!(listener.load(Ordering::Relaxed));
        assert_eq!(
            processes.lock().unwrap()["a"].state,
            LifecycleState::Sleeping
        );
    }
}
