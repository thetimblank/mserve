//! Seamless wake (opt-in, Paper/Purpur/Folia): mserve holds a server's public
//! port for its whole managed run and relays every connection to the server,
//! which listens on an internal loopback port.
//!
//! - **Sleeping:** pings get the sleeping MOTD and icon, like the sleep listener.
//! - **A join while asleep** starts the wake and is held: the handshake and
//!   Login Start are buffered until the server answers a status ping on its
//!   internal port. Then mserve connects, sends a PROXY v2 header with the
//!   player's address, replays the buffered bytes and relays both ways, so the
//!   player gets in without rejoining. Pings meanwhile read "Waking up… about
//!   N s" (the learned start time).
//! - **Hold timeout** ([`HOLD_TIMEOUT`]): a server still booting after that gets
//!   the sleep listener's graceful kick, since the client gives up around 30 s.
//! - **Online:** every connection is relayed as it comes, status pings too.
//!
//! The server side of it (the rewritten ports and `proxy-protocol`) is in
//! `server_files.rs`; `runtime_glue.rs` ties a relay to a server's runtime.
//! Tokio sockets on the app's async runtime, the same on Windows and Linux.

mod connection;
mod runtime_glue;
mod server_files;
#[cfg(test)]
mod tests;
mod yaml_keys;

pub(in crate::app) use runtime_glue::*;
pub(in crate::app) use server_files::{
    BACKEND_HOST, ProxyProtocolKey, plan_server_files, restore_server_files, rewrite_server_files,
    user_values_in_copy, user_view_of_properties,
};

use std::net::{IpAddr, SocketAddr, TcpListener};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

/// How long a join is held while the server boots. The client gives up after
/// about 30 seconds.
pub(in crate::app) const HOLD_TIMEOUT: Duration = Duration::from_secs(25);
/// How often a "sleeping" telemetry sample is recorded while asleep.
const SLEEP_SAMPLE_INTERVAL: Duration = Duration::from_secs(30);
/// How often a booting server is pinged on its internal port.
const READY_POLL: Duration = Duration::from_millis(500);

/// What the relay tells the rest of mserve.
pub(in crate::app) trait RelayHooks: Send + Sync + 'static {
    /// A player tried to join while the server sleeps: start it. Called once per
    /// wake; must not block.
    fn wake(&self);
    /// Every 30 seconds while the server sleeps.
    fn sleeping_tick(&self) {}
}

/// What the relay does with a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum RelayPhase {
    /// No server process: pings get the sleeping MOTD, a join wakes it.
    Sleeping,
    /// The server is booting: joins are held, pings get "Waking up…".
    Starting,
    /// The server answers: everything is relayed.
    Online,
    /// The relay let go of the port.
    Closed,
}

struct State {
    motd: String,
    favicon: Option<String>,
    backend: Option<SocketAddr>,
    starting_since: Instant,
    estimate_secs: u32,
    /// The start came from a join (a wake), not from the Start button.
    waking: bool,
}

struct Inner {
    phase: watch::Sender<RelayPhase>,
    state: Mutex<State>,
    cancel: CancellationToken,
    hooks: Arc<dyn RelayHooks>,
    hold_timeout: Duration,
    bind_host: String,
    port: u16,
    listener_closed: AtomicBool,
    polling: AtomicBool,
}

impl Inner {
    fn phase(&self) -> RelayPhase {
        *self.phase.borrow()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn backend(&self) -> Option<SocketAddr> {
        self.state().backend
    }

    /// Seconds the boot still needs by the estimate, rounded up to 5 (at least 5).
    fn remaining_secs(&self) -> u32 {
        let state = self.state();
        let elapsed = u32::try_from(state.starting_since.elapsed().as_secs()).unwrap_or(u32::MAX);
        let remaining = state.estimate_secs.saturating_sub(elapsed).max(1);
        remaining.div_ceil(5) * 5
    }

    /// The status a ping gets while the server isn't relayed: `(version name,
    /// MOTD, favicon)`.
    fn status(&self, phase: RelayPhase) -> (String, String, Option<String>) {
        let remaining = self.remaining_secs();
        let state = self.state();
        match phase {
            RelayPhase::Starting if state.waking => (
                "Waking up".to_string(),
                format!("§eWaking up… §7about {remaining} s"),
                state.favicon.clone(),
            ),
            RelayPhase::Starting => (
                "Starting".to_string(),
                format!("§eStarting… §7about {remaining} s"),
                state.favicon.clone(),
            ),
            _ => (
                "Sleeping".to_string(),
                state.motd.clone(),
                state.favicon.clone(),
            ),
        }
    }

    /// Turns a sleeping relay into a waking one. True for the join that did it,
    /// which then calls the wake hook.
    fn begin_wake(&self) -> bool {
        let mut state = self.state();
        let mut woke = false;
        self.phase.send_if_modified(|phase| {
            if *phase != RelayPhase::Sleeping {
                return false;
            }
            *phase = RelayPhase::Starting;
            woke = true;
            true
        });
        if woke {
            state.waking = true;
            state.starting_since = Instant::now();
        }
        woke
    }

    fn close(&self) {
        self.phase.send_replace(RelayPhase::Closed);
    }
}

/// How a new relay starts out.
pub(in crate::app) struct RelayOptions {
    pub phase: RelayPhase,
    pub motd: String,
    pub favicon: Option<String>,
    pub estimate_secs: u32,
    pub hold_timeout: Duration,
}

/// The relay on one server's public port. Dropping it lets go of the port (as
/// does [`WakeRelay::shutdown_and_wait`]); [`RelayHandle`]s don't keep it open.
pub(in crate::app) struct WakeRelay {
    handle: RelayHandle,
}

/// A non-owning handle to a relay, for changing what it does.
#[derive(Clone)]
pub(in crate::app) struct RelayHandle {
    inner: Arc<Inner>,
}

impl WakeRelay {
    /// Binds the public port on `bind_host` (the server's `server-ip`, or every
    /// interface) and starts serving it.
    pub(in crate::app) fn bind(
        bind_host: &str,
        port: u16,
        options: RelayOptions,
        hooks: Arc<dyn RelayHooks>,
    ) -> Result<Self, String> {
        let listener = match bind_host.trim_matches(['[', ']']).parse::<IpAddr>() {
            // Every interface, both IP families, like the JVM would listen.
            Ok(ip) if ip.is_unspecified() => {
                bind_dual_stack(port).or_else(|_| TcpListener::bind(SocketAddr::new(ip, port)))
            }
            Ok(ip) => TcpListener::bind(SocketAddr::new(ip, port)),
            Err(_) => TcpListener::bind((bind_host, port)),
        }
        .map_err(|err| format!("Could not hold port {port} on {bind_host}: {err}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|err| format!("Could not configure the wake relay: {err}"))?;
        let port = listener.local_addr().map_or(port, |address| address.port());

        let (phase, _) = watch::channel(options.phase);
        let inner = Arc::new(Inner {
            phase,
            state: Mutex::new(State {
                motd: options.motd,
                favicon: options.favicon,
                backend: None,
                starting_since: Instant::now(),
                estimate_secs: options.estimate_secs,
                waking: false,
            }),
            cancel: CancellationToken::new(),
            hooks,
            hold_timeout: options.hold_timeout,
            bind_host: bind_host.to_string(),
            port,
            listener_closed: AtomicBool::new(false),
            polling: AtomicBool::new(false),
        });
        tauri::async_runtime::spawn(accept_loop(listener, inner.clone()));
        Ok(WakeRelay {
            handle: RelayHandle { inner },
        })
    }

    pub(in crate::app) fn handle(&self) -> RelayHandle {
        self.handle.clone()
    }

    /// The public port it holds.
    #[cfg(test)]
    pub(in crate::app) fn port(&self) -> u16 {
        self.handle.inner.port
    }

    /// Whether it holds `port` on `bind_host`, so a new run can keep it.
    pub(in crate::app) fn holds(&self, bind_host: &str, port: u16) -> bool {
        self.handle.inner.port == port && self.handle.inner.bind_host == bind_host
    }

    /// Lets go of the port and waits (bounded) until the socket is closed.
    /// Held joins get the wake kick; relayed connections run on until the
    /// server or the player closes them.
    pub(in crate::app) fn shutdown_and_wait(self, timeout: Duration) {
        let inner = self.handle.inner.clone();
        drop(self);
        let deadline = Instant::now() + timeout;
        while !inner.listener_closed.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for WakeRelay {
    fn drop(&mut self) {
        self.handle.inner.cancel.cancel();
    }
}

impl RelayHandle {
    #[cfg(test)]
    pub(in crate::app) fn phase(&self) -> RelayPhase {
        self.inner.phase()
    }

    /// The server went to sleep: answer pings with `motd` and `favicon`, and
    /// wake it on the next join.
    pub(in crate::app) fn set_sleeping(&self, motd: String, favicon: Option<String>) {
        let mut state = self.inner.state();
        state.motd = motd;
        state.favicon = favicon;
        state.backend = None;
        state.waking = false;
        drop(state);
        if self.inner.phase() != RelayPhase::Closed {
            self.inner.phase.send_replace(RelayPhase::Sleeping);
        }
    }

    /// A run is booting on `backend`: hold joins until it answers a status
    /// ping there, then relay. A wake already in progress keeps its clock.
    pub(in crate::app) fn start_backend(&self, backend: SocketAddr, estimate_secs: u32) {
        let mut state = self.inner.state();
        state.backend = Some(backend);
        state.estimate_secs = estimate_secs;
        let mut began = false;
        self.inner.phase.send_if_modified(|phase| match phase {
            RelayPhase::Sleeping | RelayPhase::Online => {
                *phase = RelayPhase::Starting;
                began = true;
                true
            }
            _ => false,
        });
        if began {
            state.waking = false;
            state.starting_since = Instant::now();
        }
        drop(state);
        spawn_readiness_poll(self.inner.clone());
    }
}

/// A listener on every IPv4 and IPv6 address. IPv4 players arrive as mapped
/// IPv6 addresses, which the PROXY header turns back into IPv4.
fn bind_dual_stack(port: u16) -> std::io::Result<TcpListener> {
    use socket2::{Domain, Socket, Type};
    let socket = Socket::new(Domain::IPV6, Type::STREAM, None)?;
    socket.set_only_v6(false)?;
    // Lets the server bind the port right after the relay hands it over, past
    // connections left in TIME_WAIT (Windows ignores those already).
    #[cfg(unix)]
    socket.set_reuse_address(true)?;
    socket.bind(&SocketAddr::new(std::net::Ipv6Addr::UNSPECIFIED.into(), port).into())?;
    socket.listen(128)?;
    Ok(socket.into())
}

async fn accept_loop(listener: TcpListener, inner: Arc<Inner>) {
    let listener = match tokio::net::TcpListener::from_std(listener) {
        Ok(listener) => listener,
        Err(_) => {
            inner.listener_closed.store(true, Ordering::Release);
            inner.close();
            return;
        }
    };
    let mut samples = tokio::time::interval(SLEEP_SAMPLE_INTERVAL);
    samples.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // The first tick is immediate; sleep's first sample is recorded as it starts.
    samples.tick().await;
    loop {
        tokio::select! {
            () = inner.cancel.cancelled() => break,
            accepted = listener.accept() => match accepted {
                Ok((stream, peer)) => {
                    tauri::async_runtime::spawn(connection::serve(stream, peer, inner.clone()));
                }
                // Out of sockets or similar: don't spin.
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            },
            _ = samples.tick() => {
                if inner.phase() == RelayPhase::Sleeping {
                    let hooks = inner.hooks.clone();
                    tauri::async_runtime::spawn_blocking(move || hooks.sleeping_tick());
                }
            }
        }
    }
    drop(listener);
    inner.listener_closed.store(true, Ordering::Release);
    inner.close();
}

/// Pings the booting server until it answers, then switches to relaying.
fn spawn_readiness_poll(inner: Arc<Inner>) {
    if inner.polling.swap(true, Ordering::AcqRel) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        loop {
            poll_until_ready(&inner).await;
            inner.polling.store(false, Ordering::Release);
            // A new run that started while this poll was ending.
            let restart = !inner.cancel.is_cancelled()
                && inner.phase() == RelayPhase::Starting
                && !inner.polling.swap(true, Ordering::AcqRel);
            if !restart {
                break;
            }
        }
    });
}

async fn poll_until_ready(inner: &Inner) {
    loop {
        if inner.cancel.is_cancelled() || inner.phase() != RelayPhase::Starting {
            return;
        }
        if let Some(backend) = inner.backend()
            && connection::answers_status(backend).await
        {
            inner.phase.send_if_modified(|phase| {
                let starting = *phase == RelayPhase::Starting;
                if starting {
                    *phase = RelayPhase::Online;
                }
                starting
            });
            return;
        }
        tokio::select! {
            () = inner.cancel.cancelled() => return,
            () = tokio::time::sleep(READY_POLL) => {}
        }
    }
}
