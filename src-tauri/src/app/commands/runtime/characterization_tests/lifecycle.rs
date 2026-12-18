//! Reservations, stop requests and snapshots.

use super::*;
use crate::app::{LifecycleState, TpsCommandState};
use std::collections::VecDeque;
use std::time::Duration;

#[test]
fn proxy_detection_and_shutdown_commands_by_provider_name() {
    let cases: &[(&str, bool, &[&str])] = &[
        ("velocity", true, &["shutdown", "end", "stop"]),
        ("Velocity-CTD", true, &["shutdown", "end", "stop"]),
        ("bungeecord", true, &["end"]),
        ("Waterfall", true, &["end"]),
        ("paper", false, &["stop", "minecraft:stop"]),
        ("Purpur", false, &["stop", "minecraft:stop"]),
        ("spigot", false, &["stop", "minecraft:stop"]),
        ("folia", false, &["stop", "minecraft:stop"]),
        ("vanilla", false, &["stop"]),
        ("fabric", false, &["stop"]),
        ("forge", false, &["stop"]),
        ("neoforge", false, &["stop"]),
        ("", false, &["stop"]),
    ];
    for (name, is_proxy, commands) in cases {
        let mut config = manual_config();
        config.provider = Some(provider(name));
        assert_eq!(provider_is_proxy(&config), *is_proxy, "{name}");
        assert_eq!(shutdown_commands_for(&config), *commands, "{name}");
    }
    let config = manual_config();
    assert!(!provider_is_proxy(&config));
    assert_eq!(shutdown_commands_for(&config), &["stop"]);
}

#[test]
fn server_id_falls_back_to_the_key() {
    let mut config = manual_config();
    assert_eq!(resolve_server_id(&config, "c:/srv"), "c:/srv");
    config.id = Some("   ".to_string());
    assert_eq!(resolve_server_id(&config, "c:/srv"), "c:/srv");
    config.id = Some(" abc ".to_string());
    // A non-blank id is used untrimmed.
    assert_eq!(resolve_server_id(&config, "c:/srv"), " abc ");
}

#[test]
fn new_runtime_fills_defaults_from_config() {
    let mut config = manual_config();
    config.provider = Some(provider("velocity"));
    config.id = Some("srv-1".to_string());
    let runtime = new_runtime(
        "C:/srv".to_string(),
        "c:/srv",
        &config,
        "127.0.0.1".to_string(),
        25577,
        9,
        LifecycleState::RunningExternal,
    );
    assert_eq!(runtime.directory, "C:/srv");
    assert_eq!(runtime.state, LifecycleState::RunningExternal);
    assert_eq!(runtime.generation, 9);
    assert_eq!(runtime.server_port, 25577);
    assert!(runtime.is_proxy);
    assert_eq!(runtime.shutdown_commands, &["shutdown", "end", "stop"]);
    assert_eq!(runtime.server_id, "srv-1");
    assert_eq!(runtime.configured_ram, Some(2.0));
    assert_eq!(runtime.provider_version.as_deref(), Some("123"));
    assert_eq!(runtime.tps_state, TpsCommandState::Unknown);
    assert!(runtime.child.is_none() && runtime.pid.is_none() && runtime.rcon.is_none());
    assert!(runtime.java_executable.is_none());
    assert!(!runtime.stop_requested && !runtime.auto_restart && !runtime.sleep_enabled);
    assert_eq!(runtime.sleep_idle_minutes, 15);
    assert_eq!(runtime.sleep_motd, default_sleep_motd());
    assert_eq!(
        default_sleep_motd(),
        crate::app::support::DEFAULT_SLEEP_MOTD
    );
}

#[test]
fn start_reservation_is_a_starting_or_stopping_entry_with_java_and_no_process() {
    for state in [
        LifecycleState::Offline,
        LifecycleState::Starting,
        LifecycleState::Online,
        LifecycleState::Stopping,
        LifecycleState::Crashed,
        LifecycleState::RunningExternal,
        LifecycleState::Sleeping,
    ] {
        let (_, mut runtime) = runtime_with("a", "h", 1, state);
        assert!(!is_start_reservation(&runtime), "no java: {state:?}");
        assert!(is_adopted(&runtime), "{state:?}");

        runtime.java_executable = Some("java".to_string());
        assert_eq!(
            is_start_reservation(&runtime),
            matches!(state, LifecycleState::Starting | LifecycleState::Stopping),
            "{state:?}"
        );
        assert!(!is_adopted(&runtime));

        runtime.pid = Some(1);
        assert!(!is_start_reservation(&runtime), "with pid: {state:?}");
    }
}

#[test]
fn owned_directories_include_reservations_but_not_sleeping_or_adopted() {
    let mut reservation = runtime_with("a", "h", 1, LifecycleState::Starting);
    reservation.1.java_executable = Some("java".to_string());
    let mut sleeping = runtime_with("b", "h", 2, LifecycleState::Sleeping);
    sleeping.1.java_executable = Some("java".to_string());
    let adopted = runtime_with("c", "h", 3, LifecycleState::RunningExternal);
    let processes: HashMap<String, ServerRuntime> =
        [reservation, sleeping, adopted].into_iter().collect();

    assert_eq!(
        owned_running_server_directories(&processes),
        vec!["C:/servers/a".to_string()]
    );
}

#[test]
fn stop_commands_are_matched_with_namespace_or_slash() {
    // BUG-020 (fixed): `minecraft:stop` is recognized where the provider runs
    // it (Bukkit family), and a leftover `/stop` everywhere, so the exit reads
    // as requested and does not trigger auto-restart.
    assert!(is_stop_command(
        "minecraft:stop",
        &["stop", "minecraft:stop"],
        false
    ));
    assert!(!is_stop_command("minecraft:stop", &["stop"], false));
    assert!(is_stop_command("/stop", &["stop"], false));
    assert!(is_stop_command("\tStop\n", &["stop"], false));
    assert!(!is_stop_command("", &["stop"], false));
    assert!(!is_stop_command("", &["end"], true));
}

#[test]
fn mark_stopping_flags_active_states_and_leaves_terminal_ones() {
    for state in [
        LifecycleState::Starting,
        LifecycleState::Online,
        LifecycleState::Stopping,
        LifecycleState::RunningExternal,
        LifecycleState::Sleeping,
    ] {
        let (_, mut runtime) = runtime_with("a", "h", 1, state);
        mark_stopping(&mut runtime);
        assert_eq!(runtime.state, LifecycleState::Stopping, "{state:?}");
        assert!(runtime.stop_requested);
        assert!(runtime.stop_requested_at.is_some());
    }
    for state in [LifecycleState::Offline, LifecycleState::Crashed] {
        let (_, mut runtime) = runtime_with("a", "h", 1, state);
        mark_stopping(&mut runtime);
        assert_eq!(runtime.state, state);
        // The request is still recorded.
        assert!(runtime.stop_requested);
    }
}

#[test]
fn mark_stopping_cancels_a_pending_sleep_request() {
    // BUG-008: a Stop, Force Kill or console `stop` during the idle-sleep stop
    // must land Offline, so it drops the sleep request the supervisor's
    // terminal_state reads (which would otherwise pick Sleeping).
    let (_, mut runtime) = runtime_with("a", "h", 1, LifecycleState::Stopping);
    runtime.sleep_requested = true;
    mark_stopping(&mut runtime);
    assert!(!runtime.sleep_requested);
    assert!(runtime.stop_requested);
    assert_eq!(runtime.state, LifecycleState::Stopping);
}

#[test]
fn mark_sleeping_stops_with_the_sleep_request_set() {
    let (_, mut runtime) = runtime_with("a", "h", 1, LifecycleState::Online);
    mark_sleeping(&mut runtime);
    assert!(runtime.sleep_requested);
    assert!(runtime.stop_requested);
    assert!(runtime.stop_requested_at.is_some());
    assert_eq!(runtime.state, LifecycleState::Stopping);
}

#[test]
fn a_repeated_stop_request_keeps_the_first_grace_period() {
    // BUG-052: every further stop moved `stop_requested_at`, so a hung server
    // was not force-killed while the requests kept coming. A stop that cancels
    // a sleep counts too: the shutdown command went out with the sleep.
    for first in [mark_stopping, mark_sleeping] {
        let (_, mut runtime) = runtime_with("a", "h", 1, LifecycleState::Online);
        first(&mut runtime);
        let requested_at = runtime.stop_requested_at;
        std::thread::sleep(Duration::from_millis(20));
        mark_stopping(&mut runtime);
        assert_eq!(runtime.stop_requested_at, requested_at);
    }
}

#[test]
fn release_sleeping_signals_the_listener_and_reports_offline() {
    let (_, mut runtime) = runtime_with("a", "h", 25590, LifecycleState::Sleeping);
    let flag = Arc::new(AtomicBool::new(false));
    runtime.sleep_stop = Some(flag.clone());
    runtime.tunnel_address = Some("x.playit.gg".to_string());
    runtime.upnp_address = Some("1.2.3.4:25590".to_string());
    runtime.upnp_error = Some("old".to_string());

    let event = release_sleeping(&mut runtime);
    assert!(flag.load(Ordering::Relaxed));
    assert!(runtime.sleep_stop.is_none());
    assert!(runtime.tunnel_address.is_none());
    assert!(runtime.upnp_address.is_none());
    assert!(runtime.upnp_error.is_none());
    assert_eq!(event.directory, "C:/servers/a");
    assert_eq!(event.state, LifecycleState::Offline);
    assert_eq!(event.server_port, Some(25590));
    // The runtime's own state is left for the caller to remove.
    assert_eq!(runtime.state, LifecycleState::Sleeping);

    // Without a listener it is a no-op.
    stop_sleep_listener(&mut runtime);
    assert!(runtime.sleep_stop.is_none());
}

#[test]
fn snapshots_copy_the_runtime_or_report_offline() {
    let (_, mut runtime) = runtime_with("a", "h", 25580, LifecycleState::Online);
    runtime.pid = Some(77);
    runtime.exit_code = Some(1);
    runtime.stderr_tail = VecDeque::from(vec!["err".to_string()]);
    let snapshot = snapshot_from(&runtime);
    assert_eq!(snapshot.state, LifecycleState::Online);
    assert_eq!(snapshot.pid, Some(77));
    assert_eq!(snapshot.exit_code, Some(1));
    assert_eq!(snapshot.stderr_tail, vec!["err"]);
    assert_eq!(snapshot.server_port, Some(25580));
    assert!(snapshot.sample.is_none());
    assert_eq!(snapshot.started_at, Some(runtime.started_at.to_rfc3339()));

    let offline = offline_snapshot();
    assert_eq!(offline.state, LifecycleState::Offline);
    assert!(offline.pid.is_none() && offline.started_at.is_none());
    assert!(offline.server_port.is_none() && offline.sample.is_none());
    let json = serde_json::to_value(&offline).unwrap();
    assert_eq!(json["state"], "offline");
    assert!(json["serverPort"].is_null());
}
