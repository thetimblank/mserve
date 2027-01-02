//! How a run ends: spotting that the process exited, then finishing a stop or
//! crash, or handing the port to the sleep listener.

use super::auto_restart::maybe_auto_restart;
use super::decisions::{backs_up_on_close, terminal_state};
use super::events::{offline_state_event, remove_if_current, state_event};
use crate::app::support::auto_backup::{AutoBackupReason, run_auto_backup, try_claim_auto_backup};
use crate::app::support::playit;
use crate::app::support::process::{kill_child_process_group, release_child_from_app_lifetime};
use crate::app::support::rcon::RconSession;
use crate::app::support::runtime_io::emit_system_line;
use crate::app::support::sleep_listener::{
    SleepListenerParams, record_sleeping_sample, spawn_sleep_listener,
};
use crate::app::support::wake_relay::{RelayHandle, WakeRelay, restore_leftover_server_files};
use crate::app::{LifecycleState, ServerRuntime, ServerRuntimeStateEvent, TpsCommandState};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::Emitter;

/// How long a stop may take before the process is force killed. Saving a large
/// modded world can take minutes, and Force Kill is there for a hung one. A quit
/// uses the same limit.
pub(in crate::app) const STOP_LIMIT: Duration = Duration::from_secs(5 * 60);
/// The console line of a stop that is taking a while.
pub(super) const SLOW_STOP_LINE: &str = "Still saving and stopping. MSERVE waits up to 5 minutes. Force Kill stops it now, but unsaved progress is lost.";

/// When a stop says it is slow, and when it is given up on.
#[derive(Debug, Clone, Copy)]
pub(super) struct StopLimits {
    pub(super) notice: Duration,
    pub(super) kill: Duration,
}

impl StopLimits {
    pub(super) const DEFAULT: Self = Self {
        notice: Duration::from_secs(30),
        kill: STOP_LIMIT,
    };
}

pub(super) struct Snapshot {
    pub(super) directory: String,
    pub(super) state: LifecycleState,
    pub(super) pid: Option<u32>,
    pub(super) has_child: bool,
    pub(super) host: String,
    /// Where the game port is probed and pinged: the internal port behind the
    /// wake relay, else `server_port`.
    pub(super) backend_port: u16,
    /// The server takes PROXY protocol (it runs behind the relay), so mserve's
    /// own status pings need a header too.
    pub(super) proxy_protocol: bool,
    /// See `ServerRuntime::port_holders`.
    pub(super) port_holders: Option<Vec<u32>>,
    pub(super) rcon: Option<RconSession>,
    pub(super) is_proxy: bool,
    pub(super) server_id: String,
    pub(super) configured_ram: Option<f64>,
    pub(super) provider_version: Option<String>,
    pub(super) started_at: chrono::DateTime<chrono::Utc>,
    pub(super) tps_state: TpsCommandState,
    pub(super) sleep_enabled: bool,
    pub(super) sleep_idle_minutes: u32,
    /// The stop became slow on this poll: say so, once.
    pub(super) slow_stop: bool,
}

/// A terminal exit of an owned child, carrying both the state event to emit and
/// the inputs the auto-restart decision needs (captured before the entry is
/// dropped from the map).
pub(super) struct TerminalOutcome {
    pub(super) event: ServerRuntimeStateEvent,
    pub(super) directory: String,
    pub(super) auto_restart: bool,
    pub(super) requested: bool,
    pub(super) ever_online: bool,
    pub(super) force_killed: bool,
    pub(super) java_executable: Option<String>,
    /// The run's wake relay, let go of with the run.
    pub(super) relay: Option<WakeRelay>,
}

/// The server exited to enter sleep mode: the map entry is kept and a wake
/// listener is spawned instead of tearing everything down.
pub(super) struct SleepOutcome {
    pub(super) event: ServerRuntimeStateEvent,
    pub(super) params: SleepListenerParams,
    pub(super) back_up: bool,
    /// A relayed run's relay, which keeps the port instead of a sleep listener.
    pub(super) relay: Option<RelayHandle>,
}

pub(super) enum Phase1 {
    Stop,
    Terminal(TerminalOutcome),
    Sleep(SleepOutcome),
    Continue(Snapshot),
}

/// Phase 1 of a supervisor poll: reads the runtime and detects a process exit.
/// Runs under the `processes` lock, so it must stay brief.
pub(super) fn read_runtime(
    runtimes: &mut HashMap<String, ServerRuntime>,
    key: &str,
    generation: u64,
    limits: &StopLimits,
) -> Phase1 {
    let phase = match runtimes.get_mut(key) {
        None => Phase1::Stop,
        Some(runtime) if runtime.generation != generation => Phase1::Stop,
        Some(runtime) => {
            // Capture the exit status first so the mutable borrow of
            // `runtime.child` is released before we mutate `runtime`.
            let exited = runtime
                .child
                .as_mut()
                .and_then(|child| child.try_wait().ok().flatten());

            if let Some(status) = exited {
                let code = status.code();
                let requested = runtime.stop_requested || runtime.state == LifecycleState::Stopping;
                let sleep_requested = runtime.sleep_requested;
                let next = terminal_state(requested, sleep_requested, code);
                if let Some(pid) = runtime.pid {
                    release_child_from_app_lifetime(pid);
                }
                runtime.exit_code = code;
                runtime.child = None;
                runtime.stdin = None;
                runtime.pid = None;
                runtime.latest_sample = None;
                // The run's RCON connection ends with it, into sleep too: the
                // next run (a wake is a fresh start) connects anew.
                if let Some(session) = runtime.rcon.take() {
                    session.close();
                }
                // Tear the playit tunnel and UPnP forward down with the
                // server they front, except into sleep, where the wake
                // listener takes over the port and players must still be
                // able to reach it to wake the server.
                if !matches!(next, LifecycleState::Sleeping) {
                    runtime.stop_public_access();
                }

                if matches!(next, LifecycleState::Sleeping) {
                    // Enter sleep: keep the entry, clear the stop flags,
                    // and hand off to a wake listener (spawned by `enter_sleep`,
                    // outside the lock).
                    runtime.state = LifecycleState::Sleeping;
                    runtime.stop_requested = false;
                    runtime.stop_requested_at = None;
                    runtime.sleep_requested = false;
                    let params = SleepListenerParams {
                        key: key.to_string(),
                        directory: runtime.directory.clone(),
                        server_id: runtime.server_id.clone(),
                        server_port: runtime.server_port,
                        motd: runtime.sleep_motd.clone(),
                        // Read from server-icon.png as the listener starts.
                        favicon: None,
                        java_executable: runtime.java_executable.clone(),
                        generation,
                    };
                    // The relay outlives the run's process; the next run
                    // (the wake) reaches the server on a new internal port.
                    runtime.internal_port = None;
                    Phase1::Sleep(SleepOutcome {
                        event: state_event(runtime),
                        params,
                        back_up: backs_up_on_close(runtime.ever_online, runtime.force_killed),
                        relay: runtime.wake_relay.as_ref().map(WakeRelay::handle),
                    })
                } else {
                    runtime.state = next;
                    Phase1::Terminal(TerminalOutcome {
                        event: state_event(runtime),
                        directory: runtime.directory.clone(),
                        auto_restart: runtime.auto_restart,
                        requested,
                        ever_online: runtime.ever_online,
                        force_killed: runtime.force_killed,
                        java_executable: runtime.java_executable.clone(),
                        relay: runtime.wake_relay.take(),
                    })
                }
            } else {
                // Escalate a stop that has overstayed its limit.
                let stopping_for = runtime
                    .stop_requested_at
                    .filter(|_| runtime.stop_requested)
                    .map(|at| at.elapsed());
                let mut slow_stop = false;
                if let Some(waited) = stopping_for
                    && let Some(child) = runtime.child.as_mut()
                {
                    if waited >= limits.kill {
                        kill_child_process_group(child);
                        let _ = child.kill();
                        // The save was cut off: skip the on-close backup.
                        runtime.force_killed = true;
                    } else if waited >= limits.notice && !runtime.slow_stop_said {
                        runtime.slow_stop_said = true;
                        slow_stop = true;
                    }
                }
                Phase1::Continue(Snapshot {
                    slow_stop,
                    directory: runtime.directory.clone(),
                    state: runtime.state,
                    pid: runtime.pid,
                    has_child: runtime.child.is_some(),
                    host: runtime.host.clone(),
                    backend_port: runtime.backend_port(),
                    proxy_protocol: runtime.internal_port.is_some(),
                    port_holders: runtime.port_holders.clone(),
                    rcon: runtime.rcon.clone(),
                    is_proxy: runtime.is_proxy,
                    server_id: runtime.server_id.clone(),
                    configured_ram: runtime.configured_ram,
                    provider_version: runtime.provider_version.clone(),
                    started_at: runtime.started_at,
                    tps_state: runtime.tps_state,
                    sleep_enabled: runtime.sleep_enabled,
                    sleep_idle_minutes: runtime.sleep_idle_minutes,
                })
            }
        }
    };

    // A terminal exit is the end of this runtime: drop it from the
    // map so it holds no dead entries and the server can be probed
    // (and re-adopted) fresh on the next runtime query. A sleep exit
    // keeps its entry (the wake listener owns it).
    if matches!(phase, Phase1::Terminal(_)) {
        runtimes.remove(key);
    }
    phase
}

/// Announces a stop or crash, backs the server up, then restarts it if it should.
pub(super) fn finish_exit(
    mut outcome: TerminalOutcome,
    key: &str,
    processes: &Arc<Mutex<HashMap<String, ServerRuntime>>>,
    app: &tauri::AppHandle,
) {
    let directory = outcome.event.directory.clone();
    // Claim the backup slot before anything else, so a restart waits for the
    // copy (and for the port settings below).
    let back_up = backs_up_on_close(outcome.ever_online, outcome.force_killed);
    let early_claim = back_up.then(|| try_claim_auto_backup(&directory)).flatten();
    // A relayed run lets go of the public port and puts the server's own
    // port settings back, before a restart could read them.
    if let Some(relay) = outcome.relay.take() {
        relay.shutdown_and_wait(RELAY_EXIT_WAIT);
        restore_relayed_files(processes, key, app, &directory);
    }
    let _ = app.emit("server-runtime-state", outcome.event.clone());
    playit::emit_tunnel_state(app, &directory, "offline", None, None);
    // Back up the stopped (or crashed) server before any auto-restart.
    if back_up {
        run_auto_backup(
            app,
            processes,
            &directory,
            AutoBackupReason::OnClose,
            early_claim,
        );
    }
    maybe_auto_restart(key, &outcome, processes, app);
}

/// How long a run end waits for its relay to close the public port.
const RELAY_EXIT_WAIT: Duration = Duration::from_secs(6);

/// Puts back the port settings a relayed run rewrote (see `wake_relay`).
fn restore_relayed_files(
    processes: &Arc<Mutex<HashMap<String, ServerRuntime>>>,
    key: &str,
    app: &tauri::AppHandle,
    directory: &str,
) {
    if let Err(err) =
        restore_leftover_server_files(processes, key, std::path::Path::new(directory.trim()))
    {
        emit_system_line(
            app,
            directory,
            format!(
                "Could not put back the port settings seamless wake changed. mserve tries again on the next start. {err}"
            ),
        );
    }
}

/// Hands the port of a server that stopped into sleep to a wake listener.
pub(super) fn enter_sleep(
    sleep: SleepOutcome,
    key: &str,
    generation: u64,
    processes: &Arc<Mutex<HashMap<String, ServerRuntime>>>,
    app: &tauri::AppHandle,
) {
    let directory = sleep.event.directory.clone();
    let server_port = sleep.params.server_port;
    // A relayed run keeps its relay on the port: it answers pings with the
    // sleeping status and wakes the server on a join. The server's files go
    // back to the user's values while it sleeps.
    if let Some(relay) = sleep.relay {
        restore_relayed_files(processes, key, app, &directory);
        let mut params = sleep.params;
        params.refresh_from_disk();
        // Only while this sleeping run still owns the relay: a start that took
        // it over meanwhile has already pointed it at a new backend. Done
        // under the lock so such a start can't slip in between.
        let still_sleeping = processes.lock().is_ok_and(|guard| {
            guard.get(key).is_some_and(|runtime| {
                runtime.generation == generation
                    && matches!(runtime.state, LifecycleState::Sleeping)
                    && runtime.wake_relay.is_some()
            }) && {
                relay.set_sleeping(params.motd, params.favicon);
                true
            }
        });
        if !still_sleeping {
            return;
        }
        record_sleeping_sample(&params.server_id);
        let _ = app.emit("server-runtime-state", sleep.event);
        emit_system_line(
            app,
            &directory,
            "No players online. The server is now sleeping and will let the next player in as it wakes.",
        );
        if sleep.back_up {
            run_auto_backup(app, processes, &directory, AutoBackupReason::OnClose, None);
        }
        return;
    }
    // Hand the port to a wake listener. On bind failure, fall back
    // to plain offline so the server never gets stuck "sleeping"
    // with nothing holding the port.
    match spawn_sleep_listener(processes.clone(), app.clone(), sleep.params) {
        Ok(handle) => {
            // Attach the listener to *this* sleeping runtime only; if
            // a start replaced it meanwhile, shut the listener down.
            let attached = processes
                .lock()
                .is_ok_and(|mut guard| match guard.get_mut(key) {
                    Some(runtime) if runtime.generation == generation => {
                        runtime.sleep_stop = Some(handle.clone());
                        true
                    }
                    _ => false,
                });
            if !attached {
                handle.store(true, Ordering::Relaxed);
                return;
            }
            // The runtime holds the flag now. A start waits for every other
            // holder to let go (see `wait_for_listener_exit`), so don't keep it
            // through the backup below.
            drop(handle);
            let _ = app.emit("server-runtime-state", sleep.event);
            emit_system_line(
                app,
                &directory,
                "No players online. The server is now sleeping and will wake automatically when someone joins.",
            );
            // The process saved and exited, like a graceful stop
            // (unless the stop limit ran out and it was killed).
            if sleep.back_up {
                run_auto_backup(app, processes, &directory, AutoBackupReason::OnClose, None);
            }
        }
        Err(err) => {
            let Some(mut removed) = remove_if_current(processes, key, generation) else {
                // A start already replaced this runtime.
                return;
            };
            removed.stop_public_access();
            let _ = app.emit(
                "server-runtime-state",
                offline_state_event(directory.clone(), server_port),
            );
            playit::emit_tunnel_state(app, &directory, "offline", None, None);
            emit_system_line(
                app,
                &directory,
                format!("Could not enter sleep mode: {err}"),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::commands::new_runtime;
    use crate::app::support::testkit::{FakeMinecraftServer, FakeServerConfig};
    use crate::app::{RconConfig, RuntimeServerConfig};

    fn exited_child() -> std::process::Child {
        #[cfg(windows)]
        let mut command = std::process::Command::new("cmd");
        #[cfg(windows)]
        command.args(["/C", "exit 0"]);
        #[cfg(not(windows))]
        let mut command = std::process::Command::new("sh");
        #[cfg(not(windows))]
        command.args(["-c", "exit 0"]);
        let mut child = command.spawn().expect("spawn a short-lived process");
        child.wait().expect("wait for it to exit");
        child
    }

    /// An online run whose JVM exited, with its RCON session connected.
    fn exited_run(server: &FakeMinecraftServer, sleep: bool) -> (ServerRuntime, RconSession) {
        let mut runtime = new_runtime(
            "C:/servers/a".to_string(),
            "a",
            &RuntimeServerConfig::default(),
            "127.0.0.1".to_string(),
            25565,
            7,
            LifecycleState::Online,
        );
        runtime.java_executable = Some("java".to_string());
        runtime.child = Some(exited_child());
        runtime.stop_requested = true;
        runtime.sleep_requested = sleep;
        let session = RconSession::new(
            server.host.clone(),
            RconConfig {
                port: server.rcon_port.unwrap(),
                password: "secret".to_string(),
            },
        );
        session.command("tps").unwrap();
        runtime.rcon = Some(session.clone());
        (runtime, session)
    }

    /// A process that was asked to stop `ago` and is still running.
    fn stopping_run(ago: Duration) -> HashMap<String, ServerRuntime> {
        let mut runtime = new_runtime(
            "C:/servers/a".to_string(),
            "a",
            &RuntimeServerConfig::default(),
            "127.0.0.1".to_string(),
            25565,
            7,
            LifecycleState::Stopping,
        );
        #[cfg(windows)]
        let mut command = std::process::Command::new("ping");
        #[cfg(windows)]
        command.args(["-n", "60", "127.0.0.1"]);
        #[cfg(not(windows))]
        let mut command = std::process::Command::new("sleep");
        #[cfg(not(windows))]
        command.arg("60");
        command.stdout(std::process::Stdio::null());
        crate::app::support::isolate_in_own_process_group(&mut command);
        runtime.child = Some(command.spawn().expect("spawn a long-lived process"));
        runtime.stop_requested = true;
        runtime.stop_requested_at = std::time::Instant::now().checked_sub(ago);
        assert!(runtime.stop_requested_at.is_some());
        HashMap::from([("a".to_string(), runtime)])
    }

    /// Polls once; returns whether it reported a slow stop.
    fn poll(runtimes: &mut HashMap<String, ServerRuntime>, limits: &StopLimits) -> bool {
        match read_runtime(runtimes, "a", 7, limits) {
            Phase1::Continue(snapshot) => snapshot.slow_stop,
            _ => panic!("the run has not ended"),
        }
    }

    fn end(mut runtimes: HashMap<String, ServerRuntime>) {
        let child = runtimes.get_mut("a").unwrap().child.as_mut().unwrap();
        crate::app::support::kill_child_process_group(child);
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn a_stop_slower_than_ten_seconds_is_not_killed() {
        let mut runtimes = stopping_run(Duration::from_secs(11));

        assert!(!poll(&mut runtimes, &StopLimits::DEFAULT));

        let runtime = runtimes.get_mut("a").unwrap();
        assert!(!runtime.force_killed);
        assert!(
            runtime
                .child
                .as_mut()
                .unwrap()
                .try_wait()
                .unwrap()
                .is_none()
        );
        end(runtimes);
    }

    #[test]
    fn a_slow_stop_is_said_once() {
        let mut runtimes = stopping_run(Duration::from_secs(2));
        let limits = StopLimits {
            notice: Duration::from_secs(1),
            kill: Duration::from_secs(600),
        };

        assert!(poll(&mut runtimes, &limits));
        assert!(!poll(&mut runtimes, &limits));
        assert!(!runtimes["a"].force_killed);
        end(runtimes);
    }

    #[test]
    fn a_stop_past_the_limit_is_killed() {
        let mut runtimes = stopping_run(Duration::from_secs(2));
        let limits = StopLimits {
            notice: Duration::from_secs(1),
            kill: Duration::from_secs(1),
        };

        assert!(!poll(&mut runtimes, &limits));

        assert!(runtimes["a"].force_killed);
        let child = runtimes.get_mut("a").unwrap().child.as_mut().unwrap();
        assert!(!child.wait().unwrap().success());
    }

    #[test]
    fn the_rcon_session_ends_with_the_run_and_into_sleep() {
        for sleep in [false, true] {
            let server = FakeMinecraftServer::start(FakeServerConfig::default());
            let (runtime, held_by_a_caller) = exited_run(&server, sleep);
            let mut runtimes = HashMap::from([("a".to_string(), runtime)]);

            let phase = read_runtime(&mut runtimes, "a", 7, &StopLimits::DEFAULT);

            assert_eq!(matches!(phase, Phase1::Sleep(_)), sleep);
            assert!(runtimes.get("a").is_none_or(|kept| kept.rcon.is_none()));
            assert!(!held_by_a_caller.is_connected());
            // A clone still held somewhere can't reconnect to a later run.
            assert!(held_by_a_caller.command("tps").is_err());
            assert_eq!(server.rcon_connection_count(), 1);
        }
    }
}
