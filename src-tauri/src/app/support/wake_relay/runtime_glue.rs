//! Ties a wake relay to a server's runtime: who it wakes, which servers get
//! one, and the crash-safe restore of the server's files.

use super::super::super::{LifecycleState, RuntimeServerConfig, ServerRuntime};
use super::super::ports::can_bind_port;
use super::super::sleep_listener::{record_sleeping_sample, wake_sleeping_server};
use super::RelayHooks;
use super::server_files::{has_relay_sidecar, restore_server_files};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::path::Path;
use std::sync::{Arc, Mutex};

type Processes = Arc<Mutex<HashMap<String, ServerRuntime>>>;

/// The relay's hooks for a server mserve runs.
pub(in crate::app) struct AppRelayHooks {
    pub processes: Processes,
    pub app: tauri::AppHandle,
    pub key: String,
    pub server_id: String,
}

impl RelayHooks for AppRelayHooks {
    fn wake(&self) {
        wake_sleeping_server(&self.processes, &self.app, &self.key);
    }

    fn sleeping_tick(&self) {
        record_sleeping_sample(&self.server_id);
    }
}

/// Providers that read a PROXY protocol header (Paper and its forks).
pub(in crate::app) fn supports_seamless_wake(provider_name: &str) -> bool {
    matches!(
        provider_name.trim().to_ascii_lowercase().as_str(),
        "paper" | "purpur" | "folia"
    )
}

/// Whether a start of this server runs behind the wake relay: the setting is on
/// and the provider can. `plan_server_files` can still turn it down.
pub(in crate::app) fn wants_wake_relay(config: &RuntimeServerConfig) -> bool {
    config.seamless_wake && supports_seamless_wake(config.provider_name())
}

/// A free loopback port for the server to listen on behind the relay, other
/// than the ones in `avoid` (its RCON and public ports).
pub(in crate::app) fn pick_internal_port(avoid: &[u16]) -> Result<u16, String> {
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    for _ in 0..10 {
        let port = TcpListener::bind((loopback, 0))
            .and_then(|listener| listener.local_addr())
            .map_err(|err| format!("no free internal port was found ({err})."))?
            .port();
        if !avoid.contains(&port) && can_bind_port(loopback, port) {
            return Ok(port);
        }
    }
    Err("no free internal port was found.".to_string())
}

/// Restores the server files a relayed run rewrote, when its sidecar is still
/// there and no JVM can be using them: the server has no runtime, or it sleeps.
/// Covers the end of a run, and a run mserve never saw end (a crash or kill)
/// once the next start or runtime query comes. Done under the runtime lock, so
/// a start that has claimed the server (and may rewrite them) is never undone.
pub(in crate::app) fn restore_leftover_server_files(
    processes: &Processes,
    key: &str,
    directory: &Path,
) -> Result<bool, String> {
    if !has_relay_sidecar(directory) {
        return Ok(false);
    }
    let guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
    if guard
        .get(key)
        .is_some_and(|runtime| !matches!(runtime.state, LifecycleState::Sleeping))
    {
        return Ok(false);
    }
    let restored = restore_server_files(directory);
    drop(guard);
    restored
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_paper_and_its_forks_get_the_relay() {
        for name in ["paper", "Purpur", "folia"] {
            assert!(supports_seamless_wake(name), "{name}");
        }
        for name in ["vanilla", "spigot", "velocity", "fabric", ""] {
            assert!(!supports_seamless_wake(name), "{name}");
        }
        let mut config = RuntimeServerConfig {
            seamless_wake: true,
            ..Default::default()
        };
        assert!(!wants_wake_relay(&config));
        config.provider = Some(crate::app::MserveProvider {
            name: "paper".to_string(),
            file: "server.jar".to_string(),
            download_url: None,
            provider_version: "1".to_string(),
            minecraft_version: "1.21.4".to_string(),
            jdk_versions: vec![21],
            supported_telemetry: vec![],
            stable: true,
        });
        assert!(wants_wake_relay(&config));
        config.seamless_wake = false;
        assert!(!wants_wake_relay(&config));
    }

    #[test]
    fn the_internal_port_avoids_the_given_ports() {
        let port = pick_internal_port(&[]).unwrap();
        assert_ne!(port, 0);
        let other = pick_internal_port(&[port]).unwrap();
        assert_ne!(other, port);
    }
}
