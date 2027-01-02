//! Per-server lifecycle supervisor. This is the single source of truth for a
//! server's state. One supervisor thread is spawned per started (or adopted)
//! server. It:
//!   * watches the child process for exit (authoritative up/down),
//!   * probes the server port to detect "finished loading / accepting players"
//!     (the universal online signal, replacing console-log scraping),
//!   * collects a telemetry sample (SLP + sysinfo + RCON) on a cadence,
//!     persists it to the time-series store, and
//!   * emits `server-runtime-state` and `server-telemetry` events, and
//!   * triggers the automatic backups (on start, on close, on an interval), and
//!   * starts the run's Toybox scheduler once the server is online.
//!
//! The frontend is a pure consumer of these events plus a one-shot snapshot.

mod auto_restart;
mod decisions;
mod events;
mod run_end;

use super::super::{
    LifecycleState, ServerRuntime, ServerRuntimeStateEvent, ServerTelemetryEvent, TelemetrySample,
};
use super::auto_backup::{AutoBackupReason, AutoBackupSettings, spawn_auto_backup};
use super::mserve_config::follow_generated_proxy_port;
use super::process::pids_listening_on_port;
use super::quit_state::track_run_end;
use super::runtime_io::{emit_system_line, stop_request};
use super::sleep_listener::SleepSettings;
use super::telemetry::{
    StatusPingResult, collect_process_metrics, collect_status_ping_via, collect_tps_via_rcon,
    probe_port,
};
use super::telemetry_store;
use super::toybox_scheduler::spawn_toybox_scheduler;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::Emitter;

use decisions::{answered_by_port_holder, next_state, should_sleep};
pub(in crate::app) use events::*;
pub(in crate::app) use run_end::STOP_LIMIT;
use run_end::{Phase1, SLOW_STOP_LINE, StopLimits, enter_sleep, finish_exit, read_runtime};

static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

/// A monotonically increasing token stamped on each runtime when it starts. A
/// supervisor exits as soon as its runtime's generation no longer matches, so a
/// restart can never leave two supervisors fighting over one server.
pub(in crate::app) fn next_generation() -> u64 {
    NEXT_GENERATION.fetch_add(1, Ordering::Relaxed)
}

const PROBE_TIMEOUT: Duration = Duration::from_millis(700);
const PING_TIMEOUT: Duration = Duration::from_millis(700);
const STARTING_POLL: Duration = Duration::from_millis(1000);
const ONLINE_POLL: Duration = Duration::from_millis(5000);
/// How long an owned server may sit in `starting` (port not accepting) before we
/// explain in the console what mserve is waiting for. Modded servers can take
/// minutes to boot, so this only warns; it never changes the state.
const STARTING_WARNING_AFTER: Duration = Duration::from_secs(180);
/// How often an online server re-reads its interval-backup settings. One
/// minute is also the shortest interval mserve.json allows.
const INTERVAL_BACKUP_CHECK: Duration = Duration::from_secs(60);

pub(in crate::app) fn spawn_supervisor(
    processes: Arc<Mutex<HashMap<String, ServerRuntime>>>,
    app: tauri::AppHandle,
    key: String,
    generation: u64,
) {
    std::thread::spawn(move || {
        let mut external_miss_streak: u32 = 0;
        // When the server first went empty (for sleep mode). Reset on any player
        // or an unknown reading; set once players hit zero while online.
        let mut idle_since: Option<Instant> = None;
        let mut starting_warned = false;
        // Interval backups count from when the server came online (or from the
        // last interval backup); the settings are re-read once a minute.
        let mut last_interval_backup: Option<Instant> = None;
        let mut next_interval_check = Instant::now();
        // The Toybox scheduler starts once per run, when it is first online.
        let mut toybox_started = false;

        loop {
            // Phase 1: brief lock — read a snapshot and detect process exit.
            let (phase1, _run_end) = {
                let Ok(mut guard) = processes.lock() else {
                    return;
                };

                let phase = read_runtime(&mut guard, &key, generation, &StopLimits::DEFAULT);
                // On record until this thread is done with the run, so a quit
                // waits for what follows (the on-close backup among it).
                let directory = match &phase {
                    Phase1::Terminal(outcome) => Some(&outcome.event.directory),
                    Phase1::Sleep(sleep) => Some(&sleep.event.directory),
                    _ => None,
                };
                let run_end = directory.map(|directory| track_run_end(&processes, directory));
                (phase, run_end)
            };

            let mut snapshot = match phase1 {
                Phase1::Stop => return,
                Phase1::Terminal(outcome) => {
                    finish_exit(outcome, &key, &processes, &app);
                    return;
                }
                Phase1::Sleep(sleep) => {
                    enter_sleep(sleep, &key, generation, &processes, &app);
                    return;
                }
                Phase1::Continue(snapshot) => snapshot,
            };
            if snapshot.slow_stop {
                emit_system_line(&app, &snapshot.directory, SLOW_STOP_LINE);
            }

            // A new proxy writes its config file while it boots, and only then
            // is the port it listens on known. A proxy is never behind the relay.
            if snapshot.is_proxy
                && snapshot.has_child
                && let Some(port) =
                    follow_generated_proxy_port(std::path::Path::new(&snapshot.directory))
                && let Some(event) = move_run_to_port(&processes, &key, generation, port)
            {
                snapshot.backend_port = port;
                let _ = app.emit("server-runtime-state", event);
            }

            // Phase 2: slow work without the lock — probe + sample. Behind the
            // wake relay that is the server's internal port, not the relay's.
            let answering = probe_port(&snapshot.host, snapshot.backend_port, PROBE_TIMEOUT);
            // Another program's answer on a port it held before the launch says
            // nothing about this server (BUG-074).
            let held_by_other = answering
                && snapshot.port_holders.as_ref().is_some_and(|holders| {
                    answered_by_port_holder(holders, &pids_listening_on_port(snapshot.backend_port))
                });
            let accepting = answering && !held_by_other;
            let status: StatusPingResult = if accepting {
                collect_status_ping_via(
                    &snapshot.host,
                    snapshot.backend_port,
                    PING_TIMEOUT,
                    snapshot.proxy_protocol,
                )
            } else {
                StatusPingResult::default()
            };

            let decision = next_state(
                snapshot.state,
                snapshot.has_child,
                accepting,
                external_miss_streak,
            );
            external_miss_streak = decision.miss_streak;
            let new_state = decision.state;
            let external_terminal = decision.external_terminal;

            let online_now = matches!(
                new_state,
                LifecycleState::Online | LifecycleState::RunningExternal
            );

            let mut local_tps_state = snapshot.tps_state;
            let sample = if online_now {
                let tps = if snapshot.is_proxy {
                    None
                } else {
                    snapshot
                        .rcon
                        .as_ref()
                        .and_then(|session| collect_tps_via_rcon(session, &mut local_tps_state))
                };

                let metrics = snapshot
                    .pid
                    .map(|pid| collect_process_metrics(pid, snapshot.configured_ram))
                    .unwrap_or_default();

                Some(TelemetrySample {
                    timestamp: chrono::Utc::now().timestamp_millis(),
                    online: true,
                    sleeping: false,
                    players_online: status.players_online,
                    players_max: status.players_max,
                    server_version: status.server_version.clone(),
                    provider_version: snapshot.provider_version.clone(),
                    tps,
                    ram_used: metrics.ram_used,
                    ram_bytes: metrics.ram_bytes,
                    // Only a run mserve spawned has a known heap; an adopted
                    // server's `-Xmx` is whatever it was started with.
                    heap_max_gb: snapshot.configured_ram.filter(|_| snapshot.has_child),
                    cpu_used: metrics.cpu_used,
                    uptime: Some(snapshot.started_at.to_rfc3339()),
                })
            } else {
                None
            };

            // The sleep settings are read from mserve.json on every poll, so a
            // change saved while the server runs applies to the idle clock at
            // once. What the run started with is the fallback when the file can't
            // be read.
            let (sleep_enabled, sleep_idle_minutes) =
                if snapshot.has_child && !snapshot.is_proxy && online_now {
                    SleepSettings::load(&snapshot.directory)
                        .map_or((snapshot.sleep_enabled, snapshot.sleep_idle_minutes), |s| {
                            (s.enabled, s.idle_minutes)
                        })
                } else {
                    (snapshot.sleep_enabled, snapshot.sleep_idle_minutes)
                };

            let now = Instant::now();
            if sleep_enabled
                && !snapshot.is_proxy
                && snapshot.has_child
                && matches!(new_state, LifecycleState::Online)
            {
                match status.players_online {
                    // Confirmed empty: start (or keep) the idle clock.
                    Some(0) => {
                        idle_since.get_or_insert(now);
                    }
                    // Someone is on, or SLP couldn't report a count (unknown):
                    // reset — we never sleep a server we can't prove is idle.
                    _ => idle_since = None,
                }
            } else {
                idle_since = None;
            }
            let idle_for = idle_since
                .map(|since| now.duration_since(since))
                .unwrap_or_default();
            let sleep_threshold = Duration::from_secs(u64::from(sleep_idle_minutes.max(1)) * 60);
            let sleep_now = should_sleep(
                new_state,
                snapshot.has_child,
                snapshot.is_proxy,
                sleep_enabled,
                status.players_online,
                idle_for,
                sleep_threshold,
            );

            let starting_too_long = !starting_warned
                && snapshot.has_child
                && matches!(new_state, LifecycleState::Starting)
                && (chrono::Utc::now() - snapshot.started_at)
                    .to_std()
                    .is_ok_and(|elapsed| elapsed >= STARTING_WARNING_AFTER);

            // Phase 3: brief lock — write back state/sample, prepare events.
            let mut state_change: Option<ServerRuntimeStateEvent> = None;
            let mut sleep_initiated = false;
            let mut sleep_stop_write = None;
            let mut became_online = false;
            {
                let Ok(mut guard) = processes.lock() else {
                    return;
                };
                let Some(runtime) = guard.get_mut(&key) else {
                    return;
                };
                if runtime.generation != generation {
                    return;
                }

                runtime.tps_state = local_tps_state;
                // The port went quiet or is the server's now: no more lookups.
                if !held_by_other {
                    runtime.port_holders = None;
                }
                if let Some(ref sample) = sample {
                    runtime.latest_sample = Some(sample.clone());
                }
                // Latch "reached online at least once" — gates backend auto-restart
                // so only servers that actually booted get restarted on crash.
                if matches!(new_state, LifecycleState::Online) {
                    runtime.ever_online = true;
                }
                // A command (stop, sleep, restart, force-kill) changed the state
                // while phase 2 ran unlocked. It owns the transition now; writing
                // our snapshot-derived state would revert it.
                let changed_by_command = runtime.state != snapshot.state;
                if changed_by_command {
                    // Leave the state alone.
                } else if sleep_now
                    && matches!(runtime.state, LifecycleState::Online)
                    && !runtime.stop_requested
                {
                    // Idle long enough: gracefully stop into sleep mode. The exit
                    // is recognized as a sleep (not a crash) in phase 1, which
                    // spawns the wake listener.
                    runtime.sleep_requested = true;
                    runtime.stop_requested = true;
                    runtime.stop_requested_at = Some(Instant::now());
                    runtime.state = LifecycleState::Stopping;
                    sleep_stop_write = stop_request(runtime);
                    idle_since = None;
                    sleep_initiated = true;
                    state_change = Some(state_event(runtime));
                } else if runtime.state != new_state {
                    became_online = snapshot.has_child
                        && matches!(runtime.state, LifecycleState::Starting)
                        && matches!(new_state, LifecycleState::Online);
                    runtime.state = new_state;
                    state_change = Some(state_event(runtime));
                }
                // An adopted server that stopped answering is done: drop the
                // entry (see the terminal-exit removal in phase 1).
                if external_terminal
                    && let Some(session) = guard.remove(&key).and_then(|runtime| runtime.rcon)
                {
                    session.close();
                }
            }

            if let Some(stop) = sleep_stop_write {
                stop.send();
            }

            if let Some(sample) = sample {
                telemetry_store::insert_sample(&snapshot.server_id, &sample);
                let _ = app.emit(
                    "server-telemetry",
                    ServerTelemetryEvent {
                        directory: snapshot.directory.clone(),
                        sample,
                    },
                );
            }
            if let Some(event) = state_change {
                let _ = app.emit("server-runtime-state", event);
            }
            if became_online {
                // Teaches the wake kick how long this server takes to start.
                super::start_times::record_start_duration(
                    std::path::Path::new(&snapshot.directory),
                    (chrono::Utc::now() - snapshot.started_at)
                        .to_std()
                        .unwrap_or_default(),
                );
                last_interval_backup = Some(Instant::now());
                spawn_auto_backup(
                    app.clone(),
                    processes.clone(),
                    snapshot.directory.clone(),
                    AutoBackupReason::OnStart,
                );
            }
            // Owned servers only: an adopted server's backups belong to whoever
            // started it.
            if snapshot.has_child
                && matches!(new_state, LifecycleState::Online)
                && Instant::now() >= next_interval_check
            {
                next_interval_check = Instant::now() + INTERVAL_BACKUP_CHECK;
                let started = *last_interval_backup.get_or_insert_with(Instant::now);
                let settings = AutoBackupSettings::load(&snapshot.directory);
                if settings.enabled(AutoBackupReason::Interval)
                    && started.elapsed() >= settings.interval()
                {
                    last_interval_backup = Some(Instant::now());
                    spawn_auto_backup(
                        app.clone(),
                        processes.clone(),
                        snapshot.directory.clone(),
                        AutoBackupReason::Interval,
                    );
                }
            }
            // Game servers only (a proxy has no Toybox). The scheduler ends on
            // its own once the run is no longer online.
            if online_now && !snapshot.is_proxy && !toybox_started {
                toybox_started = true;
                spawn_toybox_scheduler(
                    processes.clone(),
                    app.clone(),
                    key.clone(),
                    generation,
                    snapshot.directory.clone(),
                );
            }
            if starting_too_long {
                starting_warned = true;
                emit_system_line(
                    &app,
                    &snapshot.directory,
                    format!(
                        "Still waiting for the server to accept connections on {}:{}. If it has finished loading, check that server-ip and server-port in server.properties match that address.",
                        snapshot.host, snapshot.backend_port
                    ),
                );
            }
            if sleep_initiated {
                emit_system_line(
                    &app,
                    &snapshot.directory,
                    format!(
                        "No players for {} minute(s). Putting the server to sleep.",
                        sleep_idle_minutes.max(1)
                    ),
                );
            }

            if external_terminal {
                return;
            }

            std::thread::sleep(match new_state {
                LifecycleState::Online | LifecycleState::RunningExternal => ONLINE_POLL,
                _ => STARTING_POLL,
            });
        }
    });
}

/// Points a run at `port`. The event tells the app, or `None` when the run is
/// gone or already there.
fn move_run_to_port(
    processes: &Mutex<HashMap<String, ServerRuntime>>,
    key: &str,
    generation: u64,
    port: u16,
) -> Option<ServerRuntimeStateEvent> {
    let mut guard = processes.lock().ok()?;
    let runtime = guard.get_mut(key)?;
    if runtime.generation != generation || runtime.server_port == port {
        return None;
    }
    runtime.server_port = port;
    Some(state_event(runtime))
}

#[cfg(test)]
mod characterization_tests;
