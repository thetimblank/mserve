mod process_metrics;
mod status_ping;
mod tps;

use super::super::RuntimeServerConfig;
use super::mserve_config::{default_telemetry_host, default_telemetry_port};
use super::proxy_config::ProxyKind;
use super::server_properties::read_property;
// Server List Ping (the unauthenticated status protocol every Java server and
// proxy answers). Universal source for online/players/version. The low-level
// VarInt/String codec lives in `mc_protocol` (shared with the sleep listener).

pub(in crate::app) use process_metrics::*;
pub(in crate::app) use status_ping::*;
pub(in crate::app) use tps::*;

/// The specific address a server is pinned to via `server-ip` (for a proxy, via
/// its own config file), if any. A wildcard (or empty) value means "all
/// interfaces", which loopback reaches.
fn pinned_address(directory: &std::path::Path, provider_name: &str) -> Option<String> {
    let address = match ProxyKind::from_provider_name(provider_name) {
        Some(proxy) => proxy.read_bind(directory).map(|bind| bind.host),
        None => read_property(directory, "server-ip"),
    };
    address.filter(|value| !matches!(value.as_str(), "0.0.0.0" | "::" | "[::]"))
}

pub(in crate::app) fn resolve_telemetry_target(
    config: &RuntimeServerConfig,
    directory: &std::path::Path,
) -> (String, u16) {
    let configured_host = config
        .telemetry_host
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let host = match configured_host {
        // A deliberately customized telemetry host always wins.
        Some(host) if host != default_telemetry_host() => host.to_string(),
        // The default loopback target can't reach a server pinned to a specific
        // address (it only listens there), so follow the pin — otherwise the
        // readiness probe never succeeds and the server sits in `starting`.
        _ => {
            pinned_address(directory, config.provider_name()).unwrap_or_else(default_telemetry_host)
        }
    };

    let port = config
        .telemetry_port
        .filter(|value| *value > 0)
        .unwrap_or_else(|| default_telemetry_port(directory, config.provider_name()));

    (host, port)
}

pub(in crate::app) fn infer_provider_version(config: &RuntimeServerConfig) -> Option<String> {
    config.provider.as_ref().and_then(|provider| {
        let version = provider.provider_version.trim();
        if version.is_empty() {
            None
        } else {
            Some(version.to_string())
        }
    })
}

/// L3 integration: the telemetry pipeline (probe → SLP → RCON TPS) driven against
/// the in-process fake Minecraft server. No JVM, deterministic, runs in ms.
#[cfg(test)]
mod pipeline_tests {
    use super::{collect_status_ping_via, collect_tps_via_rcon, probe_port};
    use crate::app::RconConfig;
    use crate::app::TpsCommandState;
    use crate::app::support::RconSession;
    use crate::app::support::testkit::{ClosedPort, FakeMinecraftServer, FakeServerConfig};
    use std::time::Duration;

    const TIMEOUT: Duration = Duration::from_millis(800);

    #[test]
    fn probe_detects_a_listening_port() {
        let server = FakeMinecraftServer::start(FakeServerConfig::default());
        assert!(probe_port(&server.host, server.game_port, TIMEOUT));
    }

    #[test]
    fn probe_is_false_for_a_closed_port() {
        let closed = ClosedPort::reserve();
        assert!(!probe_port(
            "127.0.0.1",
            closed.port,
            Duration::from_millis(300)
        ));
    }

    #[test]
    fn slp_reports_players_and_version() {
        let server = FakeMinecraftServer::start(FakeServerConfig {
            players_online: 3,
            players_max: 20,
            version: "1.21.1".to_string(),
            ..FakeServerConfig::default()
        });
        let status = collect_status_ping_via(&server.host, server.game_port, TIMEOUT, false);
        assert_eq!(status.players_online, Some(3));
        assert_eq!(status.players_max, Some(20));
        assert_eq!(status.server_version.as_deref(), Some("1.21.1"));
    }

    #[test]
    fn slp_against_dead_port_is_offline_default() {
        let closed = ClosedPort::reserve();
        let status =
            collect_status_ping_via("127.0.0.1", closed.port, Duration::from_millis(300), false);
        assert_eq!(status.server_version, None);
        assert_eq!(status.players_online, None);
    }

    #[test]
    fn tps_via_rcon_paper_path_and_caches_state() {
        let server = FakeMinecraftServer::start(FakeServerConfig {
            tps_response: Some("TPS from last 1m, 5m, 15m: 19.5, 20.0, 20.0".to_string()),
            ..FakeServerConfig::default()
        });
        let rcon = RconConfig {
            port: server.rcon_port.unwrap(),
            password: "secret".to_string(),
        };
        let mut state = TpsCommandState::Unknown;
        let session = RconSession::new(server.host.clone(), rcon);

        let tps = collect_tps_via_rcon(&session, &mut state);
        assert_eq!(tps, Some(19.5));
        // Detection is cached after the first success.
        assert_eq!(state, TpsCommandState::Paper);
    }

    #[test]
    fn tps_via_rcon_falls_through_to_tick_query() {
        let server = FakeMinecraftServer::start(FakeServerConfig {
            tps_response: None, // no Paper `tps` command
            tick_query_response: Some("Average time per tick: 50.0 ms".to_string()),
            ..FakeServerConfig::default()
        });
        let rcon = RconConfig {
            port: server.rcon_port.unwrap(),
            password: "secret".to_string(),
        };
        let mut state = TpsCommandState::Unknown;
        let session = RconSession::new(server.host.clone(), rcon);

        let tps = collect_tps_via_rcon(&session, &mut state);
        assert_eq!(tps, Some(20.0));
        assert_eq!(state, TpsCommandState::TickQuery);
    }

    #[test]
    fn tps_via_rcon_marks_unsupported_when_no_command_works() {
        let server = FakeMinecraftServer::start(FakeServerConfig {
            tps_response: None,
            tick_query_response: None,
            ..FakeServerConfig::default()
        });
        let rcon = RconConfig {
            port: server.rcon_port.unwrap(),
            password: "secret".to_string(),
        };
        let mut state = TpsCommandState::Unknown;
        let session = RconSession::new(server.host.clone(), rcon);

        let tps = collect_tps_via_rcon(&session, &mut state);
        assert_eq!(tps, None);
        assert_eq!(state, TpsCommandState::Unsupported);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_server_dir(properties: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "mserve-telemetry-target-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("server.properties"), properties).unwrap();
        dir
    }

    #[test]
    fn default_target_follows_a_pinned_server_ip() {
        // Regression: a server bound only to its LAN IP was probed on
        // 127.0.0.1 forever and never left `starting`.
        let dir = temp_server_dir("server-ip=192.168.1.10\nserver-port=25570\n");
        let config = RuntimeServerConfig {
            telemetry_host: Some("127.0.0.1".to_string()),
            ..RuntimeServerConfig::default()
        };
        assert_eq!(
            resolve_telemetry_target(&config, &dir),
            ("192.168.1.10".to_string(), 25570)
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_proxys_default_target_follows_its_own_bind() {
        // BUG-059: a proxy pinned to another address doesn't conflict with a
        // server on 127.0.0.1, so probing loopback would take that server for it.
        let dir = temp_server_dir("server-ip=192.168.1.10\nserver-port=25570\n");
        let mut config = RuntimeServerConfig {
            provider: Some(crate::app::support::default_provider_for_file(
                "velocity.jar",
            )),
            ..RuntimeServerConfig::default()
        };
        let mut target = |bind: &str, telemetry_host: &str| {
            std::fs::write(dir.join("velocity.toml"), format!("bind = \"{bind}\"\n")).unwrap();
            config.telemetry_host = Some(telemetry_host.to_string());
            resolve_telemetry_target(&config, &dir)
        };
        let at = |host: &str, port: u16| (host.to_string(), port);
        assert_eq!(target("10.0.0.5:25580", "127.0.0.1"), at("10.0.0.5", 25580));
        assert_eq!(target("0.0.0.0:25580", "127.0.0.1"), at("127.0.0.1", 25580));
        assert_eq!(target("[::]:25580", "127.0.0.1"), at("127.0.0.1", 25580));
        assert_eq!(target("10.0.0.5:25580", "10.0.0.9"), at("10.0.0.9", 25580));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn wildcard_server_ip_and_custom_hosts_are_left_alone() {
        let dir = temp_server_dir("server-ip=0.0.0.0\n");
        let default_config = RuntimeServerConfig::default();
        assert_eq!(
            resolve_telemetry_target(&default_config, &dir).0,
            "127.0.0.1"
        );

        let pinned = temp_server_dir("server-ip=192.168.1.10\n");
        let custom = RuntimeServerConfig {
            telemetry_host: Some("10.0.0.5".to_string()),
            ..RuntimeServerConfig::default()
        };
        assert_eq!(resolve_telemetry_target(&custom, &pinned).0, "10.0.0.5");
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(pinned);
    }
}
