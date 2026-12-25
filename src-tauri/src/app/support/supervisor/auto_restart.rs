//! Restarting a crashed server, with a cap on crash loops.

use super::run_end::TerminalOutcome;
use crate::app::ServerRuntime;
use crate::app::support::quit_state::is_quitting;
use crate::app::support::runtime_io::emit_system_line;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long to wait before a backend-initiated crash restart, so a server that
/// dies instantly on boot doesn't spin the CPU.
pub(super) const AUTO_RESTART_BACKOFF: Duration = Duration::from_secs(5);
/// Sliding window over which crash restarts are counted for the loop guard.
pub(super) const RESTART_WINDOW: Duration = Duration::from_secs(600);
/// Max crash restarts allowed within `RESTART_WINDOW` before we give up and
/// leave the server `crashed` for the user to deal with.
pub(super) const MAX_RESTARTS_IN_WINDOW: usize = 3;

/// Per-server (by runtime key) timestamps of recent backend auto-restarts, used
/// to detect a crash loop and stop retrying. Pruned to `RESTART_WINDOW` on read.
static RESTART_HISTORY: Mutex<Option<HashMap<String, VecDeque<Instant>>>> = Mutex::new(None);

/// Counts backend auto-restarts recorded for `key` within the sliding window,
/// pruning older entries. Does not record a new attempt.
pub(super) fn recent_restart_count(key: &str) -> usize {
    let Ok(mut guard) = RESTART_HISTORY.lock() else {
        return 0;
    };
    let map = guard.get_or_insert_with(HashMap::new);
    let now = Instant::now();
    let dq = map.entry(key.to_string()).or_default();
    while let Some(&front) = dq.front() {
        if now.duration_since(front) > RESTART_WINDOW {
            dq.pop_front();
        } else {
            break;
        }
    }
    dq.len()
}

/// Records a backend auto-restart attempt for `key` at the current instant.
pub(super) fn record_restart(key: &str) {
    let Ok(mut guard) = RESTART_HISTORY.lock() else {
        return;
    };
    let map = guard.get_or_insert_with(HashMap::new);
    map.entry(key.to_string())
        .or_default()
        .push_back(Instant::now());
}

/// Pure decision: should the backend auto-restart this exited server? Restarts
/// apply to any *unrequested* close (crash or clean exit), but only once the run
/// reached `online` (so boot failures like a wrong Java version fall through to
/// the frontend step-down retry) and only while under the crash-loop cap.
pub(super) fn should_auto_restart(
    auto_restart: bool,
    requested: bool,
    ever_online: bool,
    recent_attempts: usize,
) -> bool {
    auto_restart && !requested && ever_online && recent_attempts < MAX_RESTARTS_IN_WINDOW
}

/// After an owned child exits, decides whether to auto-restart it (crash
/// protection). Runs on the supervisor thread just before it exits, so the
/// restart is spawned on its own short-lived thread after a backoff. When the
/// crash-loop cap is hit, the server is left `crashed` and a note is logged.
pub(super) fn maybe_auto_restart(
    key: &str,
    outcome: &TerminalOutcome,
    processes: &Arc<Mutex<HashMap<String, ServerRuntime>>>,
    app: &tauri::AppHandle,
) {
    if !(outcome.auto_restart && !outcome.requested && outcome.ever_online)
        || is_quitting(processes)
    {
        return;
    }

    let recent = recent_restart_count(key);
    if !should_auto_restart(
        outcome.auto_restart,
        outcome.requested,
        outcome.ever_online,
        recent,
    ) {
        emit_system_line(
            app,
            &outcome.directory,
            format!(
                "Auto-restart paused after {MAX_RESTARTS_IN_WINDOW} restarts in a short window. Start the server manually once the cause is fixed."
            ),
        );
        return;
    }

    record_restart(key);
    let processes = processes.clone();
    let app = app.clone();
    let directory = outcome.directory.clone();
    let java_executable = outcome.java_executable.clone();
    emit_system_line(
        &app.clone(),
        &directory,
        "Server exited unexpectedly. Auto-restarting shortly…",
    );
    std::thread::spawn(move || {
        std::thread::sleep(AUTO_RESTART_BACKOFF);
        if let Err(err) = crate::app::commands::start_server_internal(
            directory.clone(),
            java_executable,
            processes,
            app.clone(),
        ) {
            emit_system_line(&app, &directory, format!("Auto-restart failed: {err}"));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_auto_restart_requires_all_conditions() {
        // Happy path: enabled, unrequested, reached online, under the cap.
        assert!(should_auto_restart(true, false, true, 0));
        assert!(should_auto_restart(
            true,
            false,
            true,
            MAX_RESTARTS_IN_WINDOW - 1
        ));
    }

    #[test]
    fn should_auto_restart_blocks_disabled_requested_or_boot_failures() {
        // Disabled.
        assert!(!should_auto_restart(false, false, true, 0));
        // Requested (user/console stop).
        assert!(!should_auto_restart(true, true, true, 0));
        // Never reached online — a boot failure the frontend step-down handles.
        assert!(!should_auto_restart(true, false, false, 0));
    }

    #[test]
    fn should_auto_restart_stops_after_crash_loop_cap() {
        assert!(!should_auto_restart(
            true,
            false,
            true,
            MAX_RESTARTS_IN_WINDOW
        ));
        assert!(!should_auto_restart(
            true,
            false,
            true,
            MAX_RESTARTS_IN_WINDOW + 5
        ));
    }

    #[test]
    fn restart_history_counts_and_prunes() {
        let key = "test-restart-history-key";
        assert_eq!(recent_restart_count(key), 0);
        record_restart(key);
        record_restart(key);
        assert_eq!(recent_restart_count(key), 2);
        // A distinct key is tracked independently.
        assert_eq!(recent_restart_count("other-key"), 0);
    }
}
