//! Picks the port a start binds, around ports other servers claim.

use crate::app::support::{
    can_bind_port, default_telemetry_port, listen_ips_overlap, pids_listening_on_port,
};
use crate::app::{LifecycleState, ServerRuntime};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::Path;

const DEFAULT_MC_PORT: u16 = 25565;

/// Returns the lowest port >= `start_port` that no other managed server claims
/// (see `is_port_claimed`) and that the OS lets us bind, or `None` when every
/// port up to 65535 is taken.
pub(super) fn find_next_available_port(
    processes: &HashMap<String, ServerRuntime>,
    listen_ip: IpAddr,
    start_port: u16,
    exclude_key: &str,
    can_bind: impl Fn(u16) -> bool,
) -> Option<u16> {
    // A sleeping server's own wake listener lets go of its port before the start
    // spawns, so it doesn't count as taken.
    let own_listener_port = processes
        .get(exclude_key)
        .filter(|own| matches!(own.state, LifecycleState::Sleeping))
        .map(|own| own.server_port);

    (start_port..=u16::MAX).find(|&port| {
        !is_port_claimed(processes, listen_ip, port, exclude_key)
            && (own_listener_port == Some(port) || can_bind(port))
    })
}

/// True when an active managed runtime other than `exclude_key` occupies `port`
/// on an address that overlaps `listen_ip`. Guards both sequential port
/// assignment on start and adoption of external servers (so one answering port
/// can never be attributed to two servers).
pub(super) fn is_port_claimed(
    processes: &HashMap<String, ServerRuntime>,
    listen_ip: IpAddr,
    port: u16,
    exclude_key: &str,
) -> bool {
    processes.iter().any(|(key, r)| {
        key.as_str() != exclude_key
            && listen_ips_overlap(r.listen_ip, listen_ip)
            && r.server_port == port
            && r.state.is_active()
    })
}

/// The port a start binds: `configured_port`, or the next free one when an
/// active sibling already claims it on `listen_ip`. Proxies are refused instead:
/// they bind from velocity.toml / config.yml, not the server.properties a
/// reassignment writes, so moving them would only point mserve at a port the
/// proxy never uses.
pub(super) fn resolve_start_port(
    processes: &HashMap<String, ServerRuntime>,
    listen_ip: IpAddr,
    configured_port: u16,
    key: &str,
    is_proxy: bool,
    can_bind: impl Fn(u16) -> bool,
) -> Result<u16, String> {
    if !is_port_claimed(processes, listen_ip, configured_port, key) {
        return Ok(configured_port);
    }
    if is_proxy {
        return Err(format!(
            "Port {configured_port} is already used by another running server. A proxy takes its port from its own config file (velocity.toml or config.yml), so mserve can't move it. Stop the other server, or change the port in that file and in this server's Telemetry port setting."
        ));
    }
    find_next_available_port(processes, listen_ip, DEFAULT_MC_PORT, key, can_bind).ok_or_else(
        || format!("No free port is available for this server (port {configured_port} is in use)."),
    )
}

/// Who holds the port the server is about to bind, for its supervisor to tell
/// their answer from the server's; `None` when the port is free. Never fails a
/// start: a holder may be about to let go, and Java reports a bind that failed.
pub(super) fn find_port_holders(
    directory: &Path,
    provider_name: &str,
    listen_ip: IpAddr,
    port: u16,
) -> Option<Vec<u32>> {
    // `port` is the telemetry port. When the server's own files name another
    // one, whatever answers here was never going to be the server itself.
    if default_telemetry_port(directory, provider_name) != port || can_bind_port(listen_ip, port) {
        return None;
    }
    Some(pids_listening_on_port(port))
}
