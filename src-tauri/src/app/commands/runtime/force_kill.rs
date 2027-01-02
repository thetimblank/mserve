//! Force-killing one server, or all of them when a quit gives up on waiting.

use super::Processes;
use super::reservation::{is_adopted, is_start_reservation};
use super::stop::{StopNotice, emit_offline, mark_stopping, release_sleeping, stop_sleep_listener};
use crate::app::commands::run_blocking;
use crate::app::support::{
    kill_child_process_group, kill_process_tree, offline_state_event, pid_listening_on_port,
    probe_port, remove_if_current, server_key, state_event,
};
use crate::app::{LifecycleState, RuntimeState, ServerRuntime};
use std::sync::atomic::Ordering;
use std::time::Duration;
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

/// Kills whatever listens on an adopted server's port: mserve holds no process
/// handle for it. `Err` when the server is still there afterwards.
fn kill_adopted_server(host: &str, port: u16) -> Result<String, String> {
    kill_port_listener(
        &|| pid_listening_on_port(port),
        &|| probe_port(host, port, Duration::from_millis(700)),
        &kill_process_tree,
    )
}

fn kill_port_listener(
    find_pid: &dyn Fn() -> Option<u32>,
    answers: &dyn Fn() -> bool,
    kill: &dyn Fn(u32) -> Result<(), String>,
) -> Result<String, String> {
    let gone = || Ok("Server process no longer exists. Cleared its runtime state.".to_string());
    let Some(pid) = find_pid() else {
        // Another user's process has no PID mserve can see.
        return if answers() {
            Err("Could not find the external server process to kill it. It may belong to another user. Stop it where it was started.".to_string())
        } else {
            gone()
        };
    };
    match kill(pid) {
        Ok(()) => Ok(format!("Force killed external server process (PID {pid}).")),
        // It exited by itself before the kill.
        Err(_) if find_pid().is_none() && !answers() => gone(),
        Err(err) => Err(format!(
            "Could not kill external server process (PID {pid}): {err}"
        )),
    }
}

fn force_kill_server_blocking(
    directory: &str,
    processes: &Processes,
    app: &tauri::AppHandle,
) -> Result<String, String> {
    force_kill_server_with(
        directory,
        processes,
        &kill_adopted_server,
        &|notice| match notice {
            StopNotice::State(event) => {
                let _ = app.emit("server-runtime-state", event);
            }
            StopNotice::Offline(event) => emit_offline(app, event),
        },
    )
}

fn force_kill_server_with(
    directory: &str,
    processes: &Processes,
    kill_adopted: &dyn Fn(&str, u16) -> Result<String, String>,
    notify: &dyn Fn(StopNotice),
) -> Result<String, String> {
    let key = server_key(directory);

    // Owned child: kill it directly; the supervisor reports the exit.
    let (directory, host, server_port, generation) = {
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
            notify(StopNotice::Offline(event));
            return Ok("Server is no longer sleeping.".to_string());
        }
        // Killed by the user: a restart that is waiting for this run is off.
        if let Some(cancel) = &runtime.restart_cancel {
            cancel.store(true, Ordering::Relaxed);
        }
        // An adopted server keeps its state until it is gone: the kill may be denied.
        if !is_adopted(runtime) {
            mark_stopping(runtime);
        }
        let event = state_event(runtime);
        // Still spawning: the start path kills the JVM when it sees the flag.
        // (Never port-kill here: during a wake the port may still be mserve's.)
        if is_start_reservation(runtime) {
            drop(guard);
            notify(StopNotice::State(event));
            return Ok("Start cancelled.".to_string());
        }
        if let Some(message) = force_kill_child(runtime) {
            drop(guard);
            notify(StopNotice::State(event));
            return Ok(message.to_string());
        }
        (
            runtime.directory.clone(),
            runtime.host.clone(),
            runtime.server_port,
            runtime.generation,
        )
    };

    // Adopted (externally started) server. When the kill fails it still runs, so
    // the entry stays, and its supervisor drops it once the port goes quiet.
    let message = kill_adopted(&host, server_port)?;

    // It is gone: drop the record and tell the UI (the supervisor exits with it).
    // Only clear the record we acted on; a start may have replaced it meanwhile.
    if remove_if_current(processes, &key, generation).is_some() {
        notify(StopNotice::Offline(offline_state_event(
            directory,
            server_port,
        )));
    }

    Ok(message)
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

    /// Force kills an adopted server whose kill ends in `killed`. Returns the
    /// result, the entry's state afterwards and the states reported.
    fn force_kill_adopted(
        state: LifecycleState,
        killed: Result<String, String>,
    ) -> (
        Result<String, String>,
        Option<LifecycleState>,
        Vec<LifecycleState>,
    ) {
        let mut runtime = runtime_with_exited_child();
        runtime.child = None;
        runtime.pid = None;
        runtime.java_executable = None;
        runtime.state = state;
        let key = server_key("C:/servers/a");
        let processes: Processes =
            Arc::new(Mutex::new([(key.clone(), runtime)].into_iter().collect()));
        let reported = Mutex::new(Vec::new());

        let result = force_kill_server_with(
            "C:/servers/a",
            &processes,
            &|host, port| {
                assert_eq!((host, port), ("127.0.0.1", 25565));
                killed.clone()
            },
            &|notice| {
                let (StopNotice::State(event) | StopNotice::Offline(event)) = notice;
                reported.lock().unwrap().push(event.state);
            },
        );

        let left = processes.lock().unwrap().get(&key).map(|kept| {
            assert!(!kept.stop_requested);
            kept.state
        });
        (result, left, reported.into_inner().unwrap())
    }

    #[test]
    fn a_failed_force_kill_keeps_the_adopted_server_as_it_was() {
        // BUG-102
        for state in [LifecycleState::RunningExternal, LifecycleState::Stopping] {
            let (result, left, reported) =
                force_kill_adopted(state, Err("Access is denied.".to_string()));
            assert_eq!(result.unwrap_err(), "Access is denied.");
            assert_eq!(left, Some(state));
            assert!(reported.is_empty());
        }

        let (result, left, reported) =
            force_kill_adopted(LifecycleState::RunningExternal, Ok("Killed.".to_string()));
        assert_eq!(result.unwrap(), "Killed.");
        assert_eq!(left, None);
        assert_eq!(reported, [LifecycleState::Offline]);
    }

    #[test]
    fn a_kill_fails_only_while_the_adopted_server_is_still_there() {
        // BUG-102
        let denied = |_| Err("Access is denied.".to_string());
        let killed = kill_port_listener(&|| Some(77), &|| true, &|_| Ok(()));
        assert!(killed.unwrap().contains("PID 77"));

        let err = kill_port_listener(&|| Some(77), &|| true, &denied).unwrap_err();
        assert!(err.contains("Access is denied."), "{err}");
        // Too busy to answer, but still listening.
        assert!(kill_port_listener(&|| Some(77), &|| false, &denied).is_err());
        // Listening, with a PID mserve isn't allowed to see.
        assert!(kill_port_listener(&|| None, &|| true, &denied).is_err());

        // Already gone, or gone just before the kill.
        assert!(kill_port_listener(&|| None, &|| false, &denied).is_ok());
        let lookups = std::cell::Cell::new(0);
        let exits_first = || {
            lookups.set(lookups.get() + 1);
            (lookups.get() == 1).then_some(77)
        };
        assert!(kill_port_listener(&exits_first, &|| false, &denied).is_ok());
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
