//! The seamless-wake part of a start: the relay on the public port, and the
//! server's files pointing it at an internal loopback port behind it.

use super::Processes;
use crate::app::ServerRuntime;
use crate::app::support::{
    AppRelayHooks, BACKEND_HOST, HOLD_TIMEOUT, ProxyProtocolKey, RelayOptions, RelayPhase,
    WakeRelay, pick_internal_port, restore_server_files, rewrite_server_files,
};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// How long a start waits for a relay it gives up to close its socket.
const RELAY_EXIT_WAIT: Duration = Duration::from_secs(6);

/// A relayed run that hasn't been handed to its runtime yet. Dropped before
/// that (a failed or cancelled start), it lets go of the port and puts the
/// server's files back.
pub(super) struct RelayRun {
    relay: Option<WakeRelay>,
    internal_port: u16,
    directory: PathBuf,
}

impl RelayRun {
    /// Gives the relay to the run: mserve now reaches the server on loopback at
    /// its internal port. The files stay rewritten until the run ends.
    pub(super) fn attach(mut self, runtime: &mut ServerRuntime) {
        runtime.host = BACKEND_HOST.to_string();
        runtime.internal_port = Some(self.internal_port);
        runtime.wake_relay = self.relay.take();
    }
}

impl Drop for RelayRun {
    fn drop(&mut self) {
        if let Some(relay) = self.relay.take() {
            relay.shutdown_and_wait(RELAY_EXIT_WAIT);
            if let Err(err) = restore_server_files(&self.directory) {
                eprintln!("[Server] Could not restore the files seamless wake changed: {err}");
            }
        }
    }
}

/// What a relayed start needs to know.
pub(super) struct RelayStart<'a> {
    pub(super) processes: &'a Processes,
    pub(super) app: &'a tauri::AppHandle,
    pub(super) key: &'a str,
    pub(super) server_id: String,
    pub(super) directory: &'a Path,
    pub(super) bind_host: &'a str,
    pub(super) public_port: u16,
    pub(super) rcon_port: Option<u16>,
    pub(super) estimate_secs: u32,
}

/// Puts the relay on the public port (or keeps the sleeping run's, `kept`),
/// picks the internal port and rewrites the server's files for it. The error
/// reads as the end of "Seamless wake is off for this run: …"; the start then
/// goes on without the relay, which has let go of the port by then.
pub(super) fn start_relay(
    start: &RelayStart<'_>,
    files: ProxyProtocolKey,
    kept: Option<WakeRelay>,
) -> Result<RelayRun, String> {
    let mut avoid = vec![start.public_port];
    avoid.extend(start.rcon_port);
    let internal_port = match pick_internal_port(&avoid) {
        Ok(port) => port,
        Err(err) => {
            // The start goes on without the relay: free the port for Java.
            if let Some(relay) = kept {
                relay.shutdown_and_wait(RELAY_EXIT_WAIT);
            }
            return Err(err);
        }
    };
    let relay = match kept {
        Some(relay) => relay,
        None => WakeRelay::bind(
            start.bind_host,
            start.public_port,
            RelayOptions {
                phase: RelayPhase::Starting,
                motd: String::new(),
                favicon: None,
                estimate_secs: start.estimate_secs,
                hold_timeout: HOLD_TIMEOUT,
            },
            Arc::new(AppRelayHooks {
                processes: start.processes.clone(),
                app: start.app.clone(),
                key: start.key.to_string(),
                server_id: start.server_id.clone(),
            }),
        )?,
    };
    let handle = relay.handle();
    let run = RelayRun {
        relay: Some(relay),
        internal_port,
        directory: start.directory.to_path_buf(),
    };
    rewrite_server_files(start.directory, files, start.public_port, internal_port)?;
    handle.start_backend(
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), internal_port),
        start.estimate_secs,
    );
    Ok(run)
}
