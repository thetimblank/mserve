//! Hooks for the gated real-server E2E (`tests/e2e/wake_relay.rs`): the
//! seamless-wake relay and its file rewrite, without the Tauri app around
//! them. Not used by the app itself.

use crate::app::support::{
    RelayHooks, RelayOptions, RelayPhase, WakeRelay, plan_server_files, restore_server_files,
    rewrite_server_files,
};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

struct CallbackHooks(Box<dyn Fn() + Send + Sync>);

impl RelayHooks for CallbackHooks {
    fn wake(&self) {
        (self.0)();
    }
}

/// A relay on `bind_host:port` that starts out sleeping and calls `on_wake`
/// (which must not block) when a player joins.
pub struct E2eRelay {
    relay: WakeRelay,
}

impl E2eRelay {
    /// # Errors
    /// When the port can't be bound.
    pub fn bind_sleeping(
        bind_host: &str,
        port: u16,
        hold_timeout: Duration,
        on_wake: Box<dyn Fn() + Send + Sync>,
    ) -> Result<Self, String> {
        let relay = WakeRelay::bind(
            bind_host,
            port,
            RelayOptions {
                phase: RelayPhase::Sleeping,
                motd: "E2E sleeping".to_string(),
                favicon: None,
                estimate_secs: 60,
                hold_timeout,
            },
            Arc::new(CallbackHooks(on_wake)),
        )?;
        Ok(Self { relay })
    }

    /// The server is booting on `backend`: let held joins in once it answers.
    pub fn start_backend(&self, backend: SocketAddr) {
        self.relay.handle().start_backend(backend, 60);
    }

    /// Lets go of the port.
    pub fn shutdown(self) {
        self.relay.shutdown_and_wait(Duration::from_secs(6));
    }
}

/// Points the server in `directory` at `internal_port` on loopback with
/// proxy-protocol on, as a relayed start does.
///
/// # Errors
/// When the server can't sit behind the relay, or a file can't be written.
pub fn rewrite_for_relay(
    directory: &Path,
    minecraft_version: &str,
    public_port: u16,
    internal_port: u16,
) -> Result<(), String> {
    let key = plan_server_files(directory, minecraft_version, &[])?;
    rewrite_server_files(directory, key, public_port, internal_port)
}

/// Puts the user's values back, as the end of a relayed run does.
///
/// # Errors
/// When a file can't be read or written.
pub fn restore_after_relay(directory: &Path) -> Result<bool, String> {
    restore_server_files(directory)
}
