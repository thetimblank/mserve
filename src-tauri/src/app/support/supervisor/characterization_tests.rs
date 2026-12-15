//! Characterization tests for `support/supervisor.rs`: they pin the pure
//! lifecycle decisions, the timing constants and the map/event helpers as they
//! behave today, so a later change can't silently alter them. Tests ending in
//! `_current_behaviour_possible_bug` pin behaviour recorded in
//! docs/quality/BUGS.md; flip them when fixing it.
//!
//! The supervisor loop itself (`spawn_supervisor`) needs a `tauri::AppHandle`
//! (concrete Wry runtime) plus real sockets and threads, so it is not covered
//! here.

use super::*;

const ALL_STATES: [LifecycleState; 7] = [
    LifecycleState::Offline,
    LifecycleState::Starting,
    LifecycleState::Online,
    LifecycleState::Stopping,
    LifecycleState::Crashed,
    LifecycleState::RunningExternal,
    LifecycleState::Sleeping,
];

/// A process-less runtime record (fields as the start path's reservation).
fn runtime(directory: &str, generation: u64, state: LifecycleState) -> ServerRuntime {
    ServerRuntime {
        directory: directory.to_string(),
        child: None,
        stdin: None,
        pid: Some(4242),
        started_at: chrono::DateTime::parse_from_rfc3339("2026-12-12T10:00:00+00:00")
            .unwrap()
            .with_timezone(&chrono::Utc),
        state,
        exit_code: Some(3),
        stderr_tail: VecDeque::from(vec!["first".to_string(), "second".to_string()]),
        rcon: None,
        host: "127.0.0.1".to_string(),
        listen_ip: std::net::Ipv4Addr::UNSPECIFIED.into(),
        server_port: 25570,
        is_proxy: false,
        shutdown_commands: &["stop"],
        server_id: "srv".to_string(),
        configured_ram: Some(4.0),
        provider_version: None,
        tps_state: TpsCommandState::Unknown,
        latest_sample: None,
        generation,
        stop_requested: false,
        stop_requested_at: None,
        playit_stop: None,
        tunnel_address: None,
        java_executable: Some("java".to_string()),
        auto_restart: false,
        ever_online: false,
        force_killed: false,
        sleep_enabled: false,
        sleep_idle_minutes: 15,
        sleep_motd: String::new(),
        sleep_requested: false,
        sleep_stop: None,
        upnp_stop: None,
        upnp_address: None,
        upnp_error: None,
    }
}

// ---------------------------------------------------------------------------
// Timing constants
// ---------------------------------------------------------------------------

#[test]
fn timing_constants_are_unchanged() {
    assert_eq!(AUTO_RESTART_BACKOFF, Duration::from_secs(5));
    assert_eq!(RESTART_WINDOW, Duration::from_secs(600));
    assert_eq!(MAX_RESTARTS_IN_WINDOW, 3);
    assert_eq!(PROBE_TIMEOUT, Duration::from_millis(700));
    assert_eq!(PING_TIMEOUT, Duration::from_millis(700));
    assert_eq!(STARTING_POLL, Duration::from_millis(1000));
    assert_eq!(ONLINE_POLL, Duration::from_millis(5000));
    assert_eq!(EXTERNAL_OFFLINE_STREAK, 3);
    assert_eq!(STARTING_WARNING_AFTER, Duration::from_secs(180));
    assert_eq!(STOP_GRACE, Duration::from_secs(10));
    assert_eq!(INTERVAL_BACKUP_CHECK, Duration::from_secs(60));
}

// ---------------------------------------------------------------------------
// next_state: the full transition table
// ---------------------------------------------------------------------------

#[test]
fn owned_child_only_moves_starting_to_online() {
    for prev in ALL_STATES {
        for accepting in [false, true] {
            let decision = next_state(prev, true, accepting, 7);
            let expected = if prev == LifecycleState::Starting && accepting {
                LifecycleState::Online
            } else {
                prev
            };
            assert_eq!(decision.state, expected, "{prev:?} accepting={accepting}");
            // Owning the child resets the miss streak.
            assert_eq!(decision.miss_streak, 0);
            assert!(!decision.external_terminal);
        }
    }
}

#[test]
fn accepting_port_without_child_is_running_external_except_while_stopping() {
    for prev in ALL_STATES {
        let decision = next_state(prev, false, true, 2);
        let expected = if prev == LifecycleState::Stopping {
            LifecycleState::Stopping
        } else {
            LifecycleState::RunningExternal
        };
        assert_eq!(decision.state, expected, "{prev:?}");
        assert_eq!(decision.miss_streak, 0);
        assert!(!decision.external_terminal);
    }
}

#[test]
fn silent_port_without_child_counts_misses_then_goes_offline() {
    for prev in ALL_STATES {
        let first = next_state(prev, false, false, 0);
        assert_eq!(first.state, prev, "{prev:?}");
        assert_eq!(first.miss_streak, 1);
        assert!(!first.external_terminal);

        let second = next_state(prev, false, false, 1);
        assert_eq!(second.state, prev);
        assert_eq!(second.miss_streak, 2);
        assert!(!second.external_terminal);

        let third = next_state(prev, false, false, 2);
        assert_eq!(third.state, LifecycleState::Offline);
        assert_eq!(third.miss_streak, 3);
        assert!(third.external_terminal);

        // Past the threshold it stays terminal and keeps counting.
        let later = next_state(prev, false, false, 10);
        assert_eq!(later.state, LifecycleState::Offline);
        assert_eq!(later.miss_streak, 11);
        assert!(later.external_terminal);
    }
}

// ---------------------------------------------------------------------------
// terminal_state
// ---------------------------------------------------------------------------

#[test]
fn terminal_state_full_matrix() {
    let codes = [None, Some(0), Some(1), Some(-1), Some(137)];
    for requested in [false, true] {
        for sleep_requested in [false, true] {
            for code in codes {
                let expected = if sleep_requested {
                    LifecycleState::Sleeping
                } else if requested || code == Some(0) {
                    LifecycleState::Offline
                } else {
                    LifecycleState::Crashed
                };
                assert_eq!(
                    terminal_state(requested, sleep_requested, code),
                    expected,
                    "requested={requested} sleep={sleep_requested} code={code:?}"
                );
            }
        }
    }
}

#[test]
fn killed_without_exit_code_is_a_crash() {
    // On Unix a signal-killed child has no exit code.
    assert_eq!(terminal_state(false, false, None), LifecycleState::Crashed);
}

#[test]
fn force_killed_exit_skips_the_on_close_backup_even_into_sleep() {
    // BUG-008: a sleep exit used to back up unconditionally. A force-kill (the
    // stop grace ran out) cut the save off, so it never earns the on-close
    // backup, whether the exit ends the runtime or parks it in Sleeping. (A
    // user Stop/Force Kill during the sleep transition no longer reaches
    // Sleeping at all: commands/runtime.rs `mark_stopping` clears the sleep
    // request.)
    assert!(backs_up_on_close(true, false));
    assert!(!backs_up_on_close(true, true));
    assert!(!backs_up_on_close(false, false));
    assert!(!backs_up_on_close(false, true));
}

// ---------------------------------------------------------------------------
// should_auto_restart / restart history
// ---------------------------------------------------------------------------

#[test]
fn auto_restart_cap_boundary() {
    assert!(should_auto_restart(true, false, true, 0));
    assert!(should_auto_restart(
        true,
        false,
        true,
        MAX_RESTARTS_IN_WINDOW - 1
    ));
    assert!(!should_auto_restart(
        true,
        false,
        true,
        MAX_RESTARTS_IN_WINDOW
    ));
}

#[test]
fn auto_restart_truth_table() {
    for auto_restart in [false, true] {
        for requested in [false, true] {
            for ever_online in [false, true] {
                assert_eq!(
                    should_auto_restart(auto_restart, requested, ever_online, 0),
                    auto_restart && !requested && ever_online,
                    "auto={auto_restart} requested={requested} online={ever_online}"
                );
            }
        }
    }
}

#[test]
fn restart_history_is_per_key_and_does_not_record_on_read() {
    let key = "characterization/restart-history";
    let other = "characterization/restart-history-other";
    assert_eq!(recent_restart_count(key), 0);
    assert_eq!(recent_restart_count(key), 0);
    for _ in 0..MAX_RESTARTS_IN_WINDOW {
        record_restart(key);
    }
    assert_eq!(recent_restart_count(key), MAX_RESTARTS_IN_WINDOW);
    assert!(!should_auto_restart(
        true,
        false,
        true,
        recent_restart_count(key)
    ));
    assert_eq!(recent_restart_count(other), 0);
}

// ---------------------------------------------------------------------------
// should_sleep
// ---------------------------------------------------------------------------

#[test]
fn should_sleep_only_from_online() {
    let threshold = Duration::from_secs(60);
    for state in ALL_STATES {
        assert_eq!(
            should_sleep(state, true, false, true, Some(0), threshold, threshold),
            state == LifecycleState::Online,
            "{state:?}"
        );
    }
}

#[test]
fn should_sleep_with_zero_threshold_sleeps_immediately() {
    assert!(should_sleep(
        LifecycleState::Online,
        true,
        false,
        true,
        Some(0),
        Duration::ZERO,
        Duration::ZERO,
    ));
    assert!(!should_sleep(
        LifecycleState::Online,
        true,
        false,
        true,
        Some(1),
        Duration::ZERO,
        Duration::ZERO,
    ));
}

// ---------------------------------------------------------------------------
// next_generation
// ---------------------------------------------------------------------------

#[test]
fn generations_strictly_increase() {
    let first = next_generation();
    let second = next_generation();
    let third = next_generation();
    assert!(first >= 1);
    assert!(second > first);
    assert!(third > second);
}

// ---------------------------------------------------------------------------
// state_event / offline_state_event / remove_if_current
// ---------------------------------------------------------------------------

#[test]
fn state_event_copies_the_runtime() {
    let event = state_event(&runtime("C:/srv/a", 1, LifecycleState::Crashed));
    assert_eq!(event.directory, "C:/srv/a");
    assert_eq!(event.state, LifecycleState::Crashed);
    assert_eq!(event.pid, Some(4242));
    assert_eq!(
        event.started_at.as_deref(),
        Some("2026-12-12T10:00:00+00:00")
    );
    assert_eq!(event.exit_code, Some(3));
    assert_eq!(event.stderr_tail, vec!["first", "second"]);
    assert_eq!(event.server_port, Some(25570));

    let json = serde_json::to_value(&event).unwrap();
    assert_eq!(json["state"], "crashed");
    assert_eq!(json["serverPort"], 25570);
    assert_eq!(json["stderrTail"][1], "second");
}

#[test]
fn offline_event_has_only_directory_and_port() {
    let event = offline_state_event("C:/srv/b".to_string(), 25599);
    assert_eq!(event.directory, "C:/srv/b");
    assert_eq!(event.state, LifecycleState::Offline);
    assert_eq!(event.pid, None);
    assert_eq!(event.started_at, None);
    assert_eq!(event.exit_code, None);
    assert!(event.stderr_tail.is_empty());
    assert_eq!(event.server_port, Some(25599));
    assert_eq!(serde_json::to_value(&event).unwrap()["state"], "offline");
}

#[test]
fn lifecycle_states_serialize_kebab_case() {
    let names: Vec<String> = ALL_STATES
        .iter()
        .map(|state| {
            serde_json::to_value(state)
                .unwrap()
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(
        names,
        vec![
            "offline",
            "starting",
            "online",
            "stopping",
            "crashed",
            "running-external",
            "sleeping"
        ]
    );
    let active: Vec<bool> = ALL_STATES.iter().map(|state| state.is_active()).collect();
    assert_eq!(active, vec![false, true, true, true, false, true, true]);
}

#[test]
fn remove_if_current_only_removes_the_matching_generation() {
    let processes = Arc::new(Mutex::new(HashMap::new()));
    processes
        .lock()
        .unwrap()
        .insert("a".to_string(), runtime("A", 5, LifecycleState::Online));

    assert!(remove_if_current(&processes, "a", 4).is_none());
    assert!(remove_if_current(&processes, "missing", 5).is_none());
    assert!(processes.lock().unwrap().contains_key("a"));

    let removed = remove_if_current(&processes, "a", 5).unwrap();
    assert_eq!(removed.directory, "A");
    assert!(processes.lock().unwrap().is_empty());
    assert!(remove_if_current(&processes, "a", 5).is_none());
}

#[test]
fn remove_if_current_returns_none_on_a_poisoned_lock() {
    let processes: Arc<Mutex<HashMap<String, ServerRuntime>>> =
        Arc::new(Mutex::new(HashMap::new()));
    processes
        .lock()
        .unwrap()
        .insert("a".to_string(), runtime("A", 1, LifecycleState::Online));
    let poisoner = processes.clone();
    let _ = std::thread::spawn(move || {
        let _guard = poisoner.lock().unwrap();
        panic!("poison the runtime map");
    })
    .join();

    assert!(processes.is_poisoned());
    assert!(remove_if_current(&processes, "a", 1).is_none());
}
