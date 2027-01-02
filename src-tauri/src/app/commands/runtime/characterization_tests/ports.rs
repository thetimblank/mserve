//! Port claims and reassignment.

use super::*;
use crate::app::LifecycleState;
use crate::app::commands::runtime::start_ports::{
    find_next_available_port, find_port_holders, is_port_claimed, resolve_start_port,
};
use crate::app::support::{ALL_INTERFACES, can_bind_port};

#[test]
fn port_claims_need_same_host_port_active_state_and_another_key() {
    let processes: HashMap<String, ServerRuntime> = [
        runtime_with("a", "127.0.0.1", 25565, LifecycleState::Online),
        runtime_with("b", "127.0.0.1", 25566, LifecycleState::Crashed),
        runtime_with("c", "127.0.0.1", 25567, LifecycleState::Sleeping),
    ]
    .into_iter()
    .collect();

    assert!(is_port_claimed(&processes, ip("127.0.0.1"), 25565, "x"));
    // Own key, inactive state, other address, other port: not claimed.
    assert!(!is_port_claimed(&processes, ip("127.0.0.1"), 25565, "a"));
    assert!(!is_port_claimed(&processes, ip("127.0.0.1"), 25566, "x"));
    assert!(!is_port_claimed(&processes, ip("10.0.0.2"), 25565, "x"));
    assert!(!is_port_claimed(&processes, ip("127.0.0.1"), 25568, "x"));
    // A sleeping server still holds its port.
    assert!(is_port_claimed(&processes, ip("127.0.0.1"), 25567, "x"));
}

#[test]
fn next_available_port_skips_active_ports_on_any_host() {
    // A server without a server-ip needs its port free on every address.
    let processes: HashMap<String, ServerRuntime> = [
        runtime_with("a", "127.0.0.1", 25565, LifecycleState::Online),
        runtime_with("b", "10.0.0.2", 25566, LifecycleState::Starting),
        runtime_with("c", "127.0.0.1", 25567, LifecycleState::Offline),
    ]
    .into_iter()
    .collect();

    assert_eq!(
        find_next_available_port(&processes, ALL_INTERFACES, 25565, "x", |_| true),
        Some(25567)
    );
    assert_eq!(
        find_next_available_port(&processes, ALL_INTERFACES, 25565, "a", |_| true),
        Some(25565)
    );
    assert_eq!(
        find_next_available_port(&processes, ALL_INTERFACES, 30000, "x", |_| true),
        Some(30000)
    );
    assert_eq!(
        find_next_available_port(&HashMap::new(), ALL_INTERFACES, 1, "x", |_| true),
        Some(1)
    );
    assert_eq!(
        find_next_available_port(&HashMap::new(), ALL_INTERFACES, u16::MAX, "x", |_| true),
        Some(u16::MAX)
    );
}

#[test]
fn next_available_port_returns_none_when_every_port_up_to_65535_is_claimed() {
    // BUG-031: when every port from the start up to 65535 is taken, the search
    // must not hand out the claimed 65535.
    let processes: HashMap<String, ServerRuntime> = [
        runtime_with("a", "127.0.0.1", 65534, LifecycleState::Online),
        runtime_with("b", "127.0.0.1", 65535, LifecycleState::Online),
    ]
    .into_iter()
    .collect();
    assert!(is_port_claimed(&processes, ip("127.0.0.1"), 65535, "x"));
    assert_eq!(
        find_next_available_port(&processes, ip("127.0.0.1"), 65534, "x", |_| true),
        None
    );
    // 65535 itself is still handed out when it is free.
    assert_eq!(
        find_next_available_port(&processes, ip("127.0.0.1"), 65534, "b", |_| true),
        Some(65535)
    );
}

#[test]
fn a_game_server_moves_to_the_next_free_port_when_its_port_is_claimed() {
    let processes: HashMap<String, ServerRuntime> = [runtime_with(
        "a",
        "127.0.0.1",
        25565,
        LifecycleState::Online,
    )]
    .into_iter()
    .collect();
    assert_eq!(
        resolve_start_port(&processes, ip("127.0.0.1"), 25565, "b", false, |_| true),
        Ok(25566)
    );
    assert_eq!(
        resolve_start_port(&processes, ip("127.0.0.1"), 25570, "b", false, |_| true),
        Ok(25570)
    );
}

#[test]
fn a_proxy_start_on_a_claimed_port_is_refused_instead_of_reassigned() {
    // BUG-014: proxies bind from velocity.toml / config.yml, so a reassigned
    // port written to server.properties and mserve.json was never used and
    // left the readiness probe watching the wrong port.
    let processes: HashMap<String, ServerRuntime> = [runtime_with(
        "backend",
        "127.0.0.1",
        25565,
        LifecycleState::Online,
    )]
    .into_iter()
    .collect();
    let error = resolve_start_port(&processes, ip("127.0.0.1"), 25565, "proxy", true, |_| true)
        .expect_err("a proxy must not be moved to another port");
    assert!(error.contains("25565"), "{error}");
    assert!(
        !error.contains('\u{2014}'),
        "no em dash in UI copy: {error}"
    );
    // A free port is kept as configured.
    assert_eq!(
        resolve_start_port(&processes, ip("127.0.0.1"), 25577, "proxy", true, |_| true),
        Ok(25577)
    );
}

#[test]
fn an_unpinned_server_conflicts_with_its_port_on_every_address() {
    // BUG-040: "every interface" was compared as plain 127.0.0.1, so a sibling
    // pinned to another address never counted as a conflict.
    let processes: HashMap<String, ServerRuntime> = [
        runtime_with("lan", "10.0.0.2", 25565, LifecycleState::Online),
        runtime_with("all", "0.0.0.0", 25570, LifecycleState::Online),
    ]
    .into_iter()
    .collect();

    assert!(is_port_claimed(&processes, ALL_INTERFACES, 25565, "x"));
    assert!(is_port_claimed(&processes, ip("::"), 25565, "x"));
    assert!(is_port_claimed(&processes, ip("10.0.0.3"), 25570, "x"));
    assert!(is_port_claimed(&processes, ip("::"), 25570, "x"));
    assert!(!is_port_claimed(&processes, ip("10.0.0.3"), 25565, "x"));
    assert_eq!(
        resolve_start_port(&processes, ALL_INTERFACES, 25565, "x", false, |_| true),
        Ok(25566)
    );
}

#[test]
fn next_available_port_keeps_a_port_used_on_another_pinned_address() {
    // BUG-040: the search skipped ports the claim check calls free.
    let processes: HashMap<String, ServerRuntime> = [
        runtime_with("a", "10.0.0.2", 25566, LifecycleState::Online),
        runtime_with("b", "10.0.0.2", 65535, LifecycleState::Online),
    ]
    .into_iter()
    .collect();
    for port in [25566, 65535] {
        assert_eq!(
            find_next_available_port(&processes, ip("10.0.0.3"), port, "x", |_| true),
            Some(port)
        );
    }
}

#[test]
fn a_reassigned_port_skips_ports_the_os_will_not_give_out() {
    // BUG-041: only other managed servers were checked, so a port held by an
    // unmanaged process was handed out and the JVM failed to bind it.
    let processes: HashMap<String, ServerRuntime> =
        [runtime_with("a", "0.0.0.0", 25565, LifecycleState::Online)]
            .into_iter()
            .collect();
    assert_eq!(
        resolve_start_port(&processes, ALL_INTERFACES, 25565, "b", false, |port| port
            != 25566),
        Ok(25567)
    );

    let unmanaged = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let held = unmanaged.local_addr().unwrap().port();
    let found = find_next_available_port(&processes, ALL_INTERFACES, held, "b", |port| {
        can_bind_port(ALL_INTERFACES, port)
    });
    assert_ne!(found, Some(held));
}

#[test]
fn only_a_reassignment_asks_the_os_for_the_port() {
    // The configured port is kept without a check.
    assert_eq!(
        resolve_start_port(&HashMap::new(), ALL_INTERFACES, 25565, "b", false, |_| {
            false
        }),
        Ok(25565)
    );
}

#[test]
fn a_waking_server_can_be_moved_to_the_port_its_own_listener_holds() {
    // The start stops that listener and waits for the port before it spawns.
    let processes: HashMap<String, ServerRuntime> = [
        runtime_with("a", "0.0.0.0", 25565, LifecycleState::Online),
        runtime_with("b", "0.0.0.0", 25566, LifecycleState::Sleeping),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        resolve_start_port(&processes, ALL_INTERFACES, 25565, "b", false, |port| port
            != 25566),
        Ok(25566)
    );
}

#[test]
fn a_start_notes_who_holds_the_servers_own_port() {
    // BUG-074
    let holder = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = holder.local_addr().unwrap().port();
    let directory = tempfile::tempdir().unwrap();
    let properties = directory.path().join("server.properties");
    let find = || find_port_holders(directory.path(), "paper", ALL_INTERFACES, port);

    fs::write(&properties, format!("server-port={port}\n")).unwrap();
    assert!(find().unwrap().contains(&std::process::id()));

    // Telemetry points somewhere else than the server's port: not its business.
    let other = if port == 25565 { 25566 } else { 25565 };
    fs::write(&properties, format!("server-port={other}\n")).unwrap();
    assert_eq!(find(), None);

    // Retried: a parallel test may grab the port in between.
    drop(holder);
    let free = (0..5).any(|_| {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        fs::write(&properties, format!("server-port={port}\n")).unwrap();
        find_port_holders(directory.path(), "paper", ALL_INTERFACES, port).is_none()
    });
    assert!(free);
}
