//! The state of a running server, and the events and snapshots built from it.

use super::support;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::process::Child;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// playit.gg global account status, surfaced to the tunnel settings UI.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PlayitStatus {
    pub(super) claimed: bool,
}

/// Per-server UPnP router-forward snapshot for a freshly mounted UI.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ServerUpnpInfo {
    pub(super) enabled: bool,
    /// "active" | "starting" | "error" | "off" | "disabled"
    pub(super) status: String,
    /// Public `ip:port` while the forward is active.
    pub(super) address: Option<String>,
    pub(super) error: Option<String>,
}

/// Per-server tunnel snapshot for a freshly-mounted UI.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ServerTunnelInfo {
    pub(super) enabled: bool,
    pub(super) address: Option<String>,
    /// "online" | "offline" | "disabled"
    pub(super) status: String,
    /// mserve.json `hosting_choice` ("tunnel" | "port-forward" | "local"), or
    /// `None` for a server without one. Drives the "finish tunnel setup" prompt.
    pub(super) hosting_choice: Option<String>,
}

/// The authoritative lifecycle of a server, owned by the backend supervisor and
/// serialized to the frontend (kebab-case, e.g. "running-external").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum LifecycleState {
    Offline,
    Starting,
    Online,
    Stopping,
    Crashed,
    RunningExternal,
    /// Process is down but mserve holds the server port with a wake listener:
    /// pings get a "sleeping" MOTD and a join attempt boots the real server.
    Sleeping,
}

impl LifecycleState {
    /// True while the server is (or may be) up — i.e. not `offline`/`crashed`.
    /// Active runtimes claim their host:port and count as "running" in the UI.
    /// `Sleeping` is active: the wake listener owns the port, so the port must
    /// stay claimed against sibling starts and external adoption.
    pub(super) fn is_active(self) -> bool {
        !matches!(self, LifecycleState::Offline | LifecycleState::Crashed)
    }
}

/// RCON credentials, provisioned into server.properties on start.
#[derive(Debug, Clone)]
pub(super) struct RconConfig {
    pub(super) port: u16,
    pub(super) password: String,
}

/// Which TPS command this server understands, detected once and cached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TpsCommandState {
    Unknown,
    Paper,
    TickQuery,
    Unsupported,
}

/// A single timestamped telemetry reading. Sent live to the UI and appended to
/// the SQLite time-series store behind the Statistics tab.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TelemetrySample {
    /// Unix epoch milliseconds.
    pub(super) timestamp: i64,
    pub(super) online: bool,
    /// True when the process is down but mserve holds the port in sleep mode.
    /// Mutually exclusive with `online`; a plain-offline sample has both false.
    pub(super) sleeping: bool,
    pub(super) players_online: Option<u32>,
    pub(super) players_max: Option<u32>,
    pub(super) server_version: Option<String>,
    pub(super) provider_version: Option<String>,
    pub(super) tps: Option<f64>,
    /// Process memory as a percent of `heap_max_gb`.
    pub(super) ram_used: Option<f64>,
    /// Resident set size in bytes (for absolute graphs).
    pub(super) ram_bytes: Option<u64>,
    /// The max heap (`-Xmx`) this run started with, in GB: the live cap auto
    /// RAM picked, the fixed manual heap, or the size that overrides either
    /// (an argfile, `_JAVA_OPTIONS`). Live only (not stored).
    pub(super) heap_max_gb: Option<f64>,
    /// Process CPU percent.
    pub(super) cpu_used: Option<f64>,
    /// RFC3339 process start time.
    pub(super) uptime: Option<String>,
}

/// A bucket-averaged history point from the telemetry store.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TelemetryHistoryPoint {
    pub(super) timestamp: i64,
    pub(super) online: bool,
    /// Bucket read as sleep mode: process down but the port held by the wake
    /// listener. Never true together with `online`.
    pub(super) sleeping: bool,
    pub(super) players_online: Option<u32>,
    pub(super) tps: Option<f64>,
    pub(super) ram_bytes: Option<u64>,
    pub(super) ram_used: Option<f64>,
    pub(super) cpu_used: Option<f64>,
}

/// Everything the backend tracks for one server. `child`/`stdin`/`pid` are
/// `None` for adopted (externally-started) servers we only observe.
pub(super) struct ServerRuntime {
    pub(super) directory: String,
    pub(super) child: Option<Child>,
    /// Shared so a graceful-stop or console write can happen after the
    /// `processes` lock is released (a full pipe must not wedge the map).
    pub(super) stdin: Option<support::StdinHandle>,
    pub(super) pid: Option<u32>,
    pub(super) started_at: chrono::DateTime<chrono::Utc>,
    pub(super) state: LifecycleState,
    pub(super) exit_code: Option<i32>,
    pub(super) stderr_tail: VecDeque<String>,
    /// The run's one RCON connection, shared by every RCON user (telemetry,
    /// players panel, console, whitelist reload, stop). `None` without RCON
    /// (proxies, RCON off, or not provisioned yet). Clone it out under the
    /// `processes` lock and do the I/O after releasing that lock. Closed at
    /// run end; a new run (new `generation`) gets a fresh one.
    pub(super) rcon: Option<support::RconSession>,
    /// Where mserve connects to for telemetry and RCON.
    pub(super) host: String,
    /// Where the server accepts players; unspecified means every interface.
    pub(super) listen_ip: std::net::IpAddr,
    /// The public port players join on. Behind the wake relay that is the
    /// relay's port, and the server itself listens on `internal_port`.
    pub(super) server_port: u16,
    /// The loopback port a relayed run's server listens on (seamless wake), or
    /// `None` when the server holds `server_port` itself.
    pub(super) internal_port: Option<u16>,
    /// Set while something else held this run's port as it launched: the PIDs
    /// that listened on it then (empty when they can't be looked up). Until
    /// another process listens there, an answering port isn't this server.
    pub(super) port_holders: Option<Vec<u32>>,
    /// The seamless-wake relay holding `server_port` for this run, also while
    /// the server sleeps. Dropping it lets go of the port.
    pub(super) wake_relay: Option<support::WakeRelay>,
    pub(super) is_proxy: bool,
    /// Console commands that shut this server down; the first is the one mserve
    /// sends for a graceful stop (`stop` for game servers, `end`/`shutdown` for
    /// proxies).
    pub(super) shutdown_commands: &'static [&'static str],
    pub(super) server_id: String,
    pub(super) configured_ram: Option<f64>,
    pub(super) provider_version: Option<String>,
    pub(super) tps_state: TpsCommandState,
    pub(super) latest_sample: Option<TelemetrySample>,
    pub(super) generation: u64,
    pub(super) stop_requested: bool,
    pub(super) stop_requested_at: Option<Instant>,
    /// The console has been told that the stop is taking a while.
    pub(super) slow_stop_said: bool,
    /// Set while a restart waits for this run to end. Force Kill sets the flag
    /// to call the restart off.
    pub(super) restart_cancel: Option<Arc<AtomicBool>>,
    /// Stop handle for this server's in-process playit agent (when tunneling is
    /// enabled): cancel it to shut the agent down. `None` until the tunnel has
    /// finished coming up (it is provisioned asynchronously after start).
    pub(super) playit_stop: Option<tokio_util::sync::CancellationToken>,
    /// Public tunnel address once the agent is online (for the runtime snapshot).
    pub(super) tunnel_address: Option<String>,
    /// The java executable this run was spawned with, so backend-initiated
    /// restarts/wakes don't depend on the frontend re-resolving Java.
    /// `None` for adopted servers.
    pub(super) java_executable: Option<String>,
    /// Mirrors mserve.json `auto_restart` at spawn time; owned children only.
    pub(super) auto_restart: bool,
    /// The run reached Online at least once. Gates backend auto-restart so
    /// boot failures (wrong Java, bad config) stay with the frontend retry.
    pub(super) ever_online: bool,
    /// The user force-killed this run, so its exit skips the on-close backup
    /// (the world wasn't saved).
    pub(super) force_killed: bool,
    /// Sleep-mode config mirrored from mserve.json at spawn time.
    pub(super) sleep_enabled: bool,
    pub(super) sleep_idle_minutes: u32,
    pub(super) sleep_motd: String,
    /// The supervisor initiated an idle stop: the terminal state becomes
    /// `Sleeping` (wake listener) instead of `Offline`.
    pub(super) sleep_requested: bool,
    /// Shutdown flag for the wake listener while `state == Sleeping`.
    pub(super) sleep_stop: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// Stop handle for this run's UPnP router mapping task (when `upnp_enabled`):
    /// cancel it and the task removes the mapping. Set as soon as the task starts.
    pub(super) upnp_stop: Option<tokio_util::sync::CancellationToken>,
    /// Public `ip:port` once the router accepted the forward.
    pub(super) upnp_address: Option<String>,
    /// Why this run's forward failed (kept for a freshly mounted settings UI).
    pub(super) upnp_error: Option<String>,
}

impl ServerRuntime {
    /// The port mserve probes, pings and reaches the server's game port on:
    /// its internal port behind the relay, else the public one.
    pub(super) fn backend_port(&self) -> u16 {
        self.internal_port.unwrap_or(self.server_port)
    }

    /// Lets go of what holds a sleeping or relayed server's public port: the
    /// sleep listener or the wake relay.
    pub(super) fn release_port_holders(&mut self) {
        if let Some(flag) = self.sleep_stop.take() {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        // Dropping the relay closes its socket.
        self.wake_relay = None;
    }

    /// Takes down what makes the server publicly reachable: the playit agent and
    /// the UPnP router mapping. Both tasks clean up after themselves on cancel.
    pub(super) fn stop_public_access(&mut self) {
        if let Some(stop) = self.playit_stop.take() {
            stop.cancel();
        }
        self.tunnel_address = None;
        if let Some(stop) = self.upnp_stop.take() {
            stop.cancel();
        }
        self.upnp_address = None;
        self.upnp_error = None;
    }
}

#[derive(Default, Clone)]
pub(super) struct RuntimeState {
    pub(super) processes: Arc<Mutex<HashMap<String, ServerRuntime>>>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ServerOutputEvent {
    pub(super) directory: String,
    pub(super) stream: String,
    pub(super) line: String,
}

/// Emitted whenever a server's lifecycle state changes.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ServerRuntimeStateEvent {
    pub(super) directory: String,
    pub(super) state: LifecycleState,
    pub(super) pid: Option<u32>,
    pub(super) started_at: Option<String>,
    pub(super) exit_code: Option<i32>,
    pub(super) stderr_tail: Vec<String>,
    /// The actual port the server is bound to. Always carried so the frontend
    /// can keep its view of the address current (e.g. when we reassigned a
    /// conflicting port before spawn).
    pub(super) server_port: Option<u16>,
    /// The run is ending because it was asked to (Stop, Force Kill, Restart or
    /// a console stop), so it isn't a failed boot to recover from.
    pub(super) stop_requested: bool,
}

/// Emitted on each telemetry sample for a running server.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ServerTelemetryEvent {
    pub(super) directory: String,
    pub(super) sample: TelemetrySample,
}

/// One-shot snapshot returned by `get_server_runtime` so a freshly-mounted UI
/// can render current state without waiting for the next event.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ServerRuntimeSnapshot {
    pub(super) state: LifecycleState,
    pub(super) pid: Option<u32>,
    pub(super) started_at: Option<String>,
    pub(super) exit_code: Option<i32>,
    pub(super) stderr_tail: Vec<String>,
    pub(super) sample: Option<TelemetrySample>,
    /// The actual port the server is bound to (`None` when not tracked).
    pub(super) server_port: Option<u16>,
}
