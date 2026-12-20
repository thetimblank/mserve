//! Sleep-mode wake listener (lazymc-style). While a server is `Sleeping`, mserve
//! holds its TCP port with this listener and speaks just enough of the Minecraft
//! protocol to (a) answer a Server-List-Ping with a "sleeping" MOTD and (b) turn
//! a join attempt into a wake: it disconnects the client with a friendly message
//! and boots the real server.
//!
//! The listener keeps the port through the start's prepare step, so players who
//! join in the meantime get the same message instead of "Connection refused". The
//! start lets go of it (see `WakeHandoff`) right before spawning Java.
//!
//! A server with seamless wake on gets the wake relay (`wake_relay.rs`) instead,
//! which reuses the wake, the kick message and the sleeping status from here.
//!
//! std sockets only (no async) so it builds identically on Windows and Linux.

use super::super::commands::server_icon_favicon;
use super::super::{LifecycleState, RuntimeServerConfig, ServerRuntime, TelemetrySample};
use super::core::get_runtime_config;
use super::mc_protocol::{
    build_login_disconnect_packet, build_status_packet, build_status_response_json, read_handshake,
    read_varint_from_stream, with_packet_length,
};
use super::mserve_config::{DEFAULT_SLEEP_IDLE_MINUTES, DEFAULT_SLEEP_MOTD};
use super::playit;
use super::runtime_io::emit_system_line;
use super::server_properties::read_property;
use super::start_times::estimated_start_secs;
use super::supervisor::{offline_state_event, remove_if_current};
use super::telemetry::probe_port;
use super::telemetry_store;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::Emitter;

type Processes = Arc<Mutex<HashMap<String, ServerRuntime>>>;

/// Per-connection I/O timeout — a client that stalls mid-handshake shouldn't wedge
/// the (single-threaded) accept loop.
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(3);
/// Idle sleep between non-blocking accept polls.
const ACCEPT_POLL: Duration = Duration::from_millis(150);
/// How often to persist a "sleeping" telemetry sample while the listener holds
/// the port, so the availability history can tell sleep apart from plain offline.
const SLEEP_SAMPLE_INTERVAL: Duration = Duration::from_secs(30);
/// How long a joining client gets to send its Login Start after the handshake.
/// Real clients send both in one go.
const LOGIN_START_TIMEOUT: Duration = Duration::from_secs(1);
/// Largest Login Start we read. 1.19 to 1.19.2 add a public key and signature,
/// still well under this.
const MAX_LOGIN_START: usize = 4096;
/// How long a kicked client gets to close its end after reading the Disconnect.
const CLIENT_CLOSE_WAIT: Duration = Duration::from_millis(1500);
/// After we close our sending side, how long to keep reading from a client that
/// still hasn't closed.
const AFTER_SHUTDOWN_WAIT: Duration = Duration::from_millis(500);
/// The longest single read while waiting for a client to close, so a start
/// that wants the port back (the shutdown flag) is noticed quickly.
const CLOSE_WAIT_SLICE: Duration = Duration::from_millis(100);
/// Bytes we read (and drop) at most while waiting for a client to close.
const MAX_DRAIN_BYTES: usize = 16 * 1024;

/// Message shown to a joining player while the server boots.
pub(in crate::app) fn wake_message(estimate_secs: u32) -> String {
    format!("§eWaking the server up…\n§7Rejoin in about {estimate_secs} seconds.")
}

/// The sleep settings in mserve.json. The supervisor reads them on every poll
/// and the listener when sleep starts, so a change saved while the server runs
/// applies without a restart.
#[derive(Debug, PartialEq)]
pub(in crate::app) struct SleepSettings {
    pub enabled: bool,
    pub idle_minutes: u32,
    pub motd: String,
}

impl SleepSettings {
    fn from_config(config: &RuntimeServerConfig) -> Self {
        Self {
            enabled: config.sleep_enabled,
            idle_minutes: config
                .sleep_idle_minutes
                .unwrap_or(DEFAULT_SLEEP_IDLE_MINUTES)
                .max(1),
            // Kept verbatim: leading spaces are the MOTD editor's alignment padding.
            motd: config
                .sleep_motd
                .clone()
                .filter(|motd| !motd.trim().is_empty())
                .unwrap_or_else(|| DEFAULT_SLEEP_MOTD.to_string()),
        }
    }

    /// `None` when mserve.json can't be read; callers keep what they had.
    pub(in crate::app) fn load(directory: &str) -> Option<Self> {
        get_runtime_config(Path::new(directory.trim()))
            .ok()
            .map(|config| Self::from_config(&config))
    }
}

/// Everything the listener needs to serve pings and wake the server.
pub(in crate::app) struct SleepListenerParams {
    pub key: String,
    pub directory: String,
    pub server_id: String,
    pub server_port: u16,
    /// What the server was started with; `spawn_sleep_listener` replaces it with
    /// the MOTD in mserve.json as sleep starts (see [`Self::refresh_from_disk`]).
    pub motd: String,
    /// `data:image/png;base64,…` of `server-icon.png`, read as sleep starts.
    pub favicon: Option<String>,
    pub java_executable: Option<String>,
    pub generation: u64,
}

impl SleepListenerParams {
    /// Reads the MOTD from mserve.json (so one saved while the server ran, or
    /// before pressing Sleep, is what players see) and the favicon from
    /// `server-icon.png`. A file that can't be read leaves the old MOTD and no
    /// favicon.
    pub(in crate::app) fn refresh_from_disk(&mut self) {
        if let Some(settings) = SleepSettings::load(&self.directory) {
            self.motd = settings.motd;
        }
        self.favicon = server_icon_favicon(Path::new(self.directory.trim()));
    }
}

/// Binds the wake listener and starts its accept loop on a background thread.
/// Returns a shutdown flag: flip it (and let the port free) to stop the listener.
pub(in crate::app) fn spawn_sleep_listener(
    processes: Processes,
    app: tauri::AppHandle,
    mut params: SleepListenerParams,
) -> Result<Arc<AtomicBool>, String> {
    params.refresh_from_disk();
    let bind_host = resolve_bind_host(Path::new(&params.directory));
    let bind_addr = format!("{bind_host}:{}", params.server_port);
    let listener = TcpListener::bind(&bind_addr)
        .map_err(|err| format!("Could not bind sleep listener on {bind_addr}: {err}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|err| format!("Could not configure sleep listener: {err}"))?;

    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_thread = shutdown.clone();
    std::thread::spawn(move || {
        run_accept_loop(&listener, processes, app, params, &shutdown_thread);
        // Close the socket before letting go of the flag, so a start waiting in
        // `wait_for_listener_exit` knows the port is free once it returns.
        drop(listener);
        drop(shutdown_thread);
    });
    Ok(shutdown)
}

/// Waits (bounded by `timeout`) until the listener behind `shutdown` has closed
/// its socket and exited. Call it after flipping the flag, holding the last other
/// reference: the listener thread drops its own once the socket is closed.
pub(in crate::app) fn wait_for_listener_exit(shutdown: &Arc<AtomicBool>, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while Arc::strong_count(shutdown) > 1 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Binds LAN-wide by default, or to `server-ip` when the server pins one.
pub(in crate::app) fn resolve_bind_host(directory: &Path) -> String {
    read_property(directory, "server-ip").unwrap_or_else(|| "0.0.0.0".to_string())
}

/// The address to probe to reach whatever is bound on `bind_host`: a wildcard
/// bind answers on loopback; a pinned address only answers on itself.
fn probe_host_for_bind(bind_host: &str) -> &str {
    match bind_host {
        "0.0.0.0" | "::" | "[::]" => "127.0.0.1",
        pinned => pinned,
    }
}

/// Waits (bounded, ~6s) until nothing answers on the server's port any more, so
/// a freshly-released wake listener doesn't make the real server's bind fail.
/// Probes the address the listener actually bound (see [`resolve_bind_host`]).
pub(in crate::app) fn wait_for_port_release(directory: &Path, port: u16) {
    let bind_host = resolve_bind_host(directory);
    let probe_host = probe_host_for_bind(&bind_host);
    for _ in 0..15 {
        if !probe_port(probe_host, port, Duration::from_millis(200)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn run_accept_loop(
    listener: &TcpListener,
    processes: Processes,
    app: tauri::AppHandle,
    params: SleepListenerParams,
    shutdown: &Arc<AtomicBool>,
) {
    // Record an initial sleeping sample immediately so the sleep window shows up
    // in availability history without waiting a full interval, then on a cadence.
    record_sleeping_sample(&params.server_id);
    let mut last_sample = Instant::now();
    let kick_message = wake_message(estimated_start_secs(Path::new(&params.directory)));
    let params = Arc::new(params);
    // Set by the first join. The start it kicks off keeps this listener (and the
    // port) until it is ready to spawn Java; later joins only get the kick.
    let mut waking = false;

    loop {
        if shutdown.load(Ordering::Relaxed) {
            return;
        }
        // Exit once nothing can signal us any more (the runtime that held our
        // flag was removed or replaced without it): belt and braces against a
        // leaked thread squatting on the port.
        if listener_orphaned(shutdown) {
            return;
        }

        if !waking && last_sample.elapsed() >= SLEEP_SAMPLE_INTERVAL {
            record_sleeping_sample(&params.server_id);
            last_sample = Instant::now();
        }

        match listener.accept() {
            Ok((stream, _addr)) => {
                let status = StatusInfo {
                    motd: &params.motd,
                    favicon: params.favicon.as_deref(),
                };
                handle_connection(stream, status, &kick_message, shutdown, || {
                    if waking {
                        return;
                    }
                    waking = true;
                    // A start the user (or another wake) began already holds our
                    // flag and will let go of the port itself.
                    if still_sleeping(&processes, &params.key, params.generation) {
                        let (processes, app, params) =
                            (processes.clone(), app.clone(), params.clone());
                        std::thread::spawn(move || wake_server(&processes, &app, &params));
                    }
                })
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(ACCEPT_POLL);
            }
            Err(_) => {
                std::thread::sleep(ACCEPT_POLL);
            }
        }
    }
}

/// True when this thread holds the only reference to its shutdown flag, so no
/// runtime entry or start can ever stop it.
fn listener_orphaned(shutdown: &Arc<AtomicBool>) -> bool {
    Arc::strong_count(shutdown) == 1
}

/// True while the map still holds our sleeping runtime at the same generation,
/// i.e. no start has taken the server over yet.
fn still_sleeping(processes: &Processes, key: &str, generation: u64) -> bool {
    let Ok(guard) = processes.lock() else {
        return false;
    };
    guard.get(key).is_some_and(|runtime| {
        runtime.generation == generation && matches!(runtime.state, LifecycleState::Sleeping)
    })
}

/// Persists one `sleeping` telemetry sample (process down, port held) so the
/// availability chart can render sleep as its own state. Best-effort; a stable
/// `server_id` is required (empty ids are skipped by the store).
pub(in crate::app) fn record_sleeping_sample(server_id: &str) {
    telemetry_store::insert_sample(
        server_id,
        &TelemetrySample {
            timestamp: chrono::Utc::now().timestamp_millis(),
            online: false,
            sleeping: true,
            ..Default::default()
        },
    );
}

/// What a status ping is answered with.
#[derive(Clone, Copy)]
struct StatusInfo<'a> {
    motd: &'a str,
    favicon: Option<&'a str>,
}

/// Serves one client: a status ping gets the sleeping MOTD (and favicon); a
/// login (or transfer) attempt calls `on_join`, then gets kicked with
/// `kick_message`. Once `shutdown` is set, the kick stops waiting for the client
/// so the listener can free the port.
fn handle_connection(
    mut stream: TcpStream,
    status: StatusInfo<'_>,
    kick_message: &str,
    shutdown: &AtomicBool,
    on_join: impl FnOnce(),
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(CONNECTION_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CONNECTION_TIMEOUT));

    let Ok(handshake) = read_handshake(&mut stream) else {
        return;
    };

    match handshake.next_state {
        // Status: answer the ping so the server list shows the sleeping MOTD.
        1 => {
            let json =
                build_status_response_json(status.motd, handshake.protocol_version, status.favicon);
            if stream.write_all(&build_status_packet(&json)).is_ok() {
                let _ = stream.flush();
                // Best-effort pong so the client shows a latency instead of "?".
                echo_ping(&mut stream);
            }
        }
        // Login (2) or transfer (3): wake first, so the kick's waits don't delay it.
        _ => {
            on_join();
            kick_gracefully(&mut stream, kick_message, shutdown);
        }
    }
}

/// Disconnects a joining client with `message` in a way that gets it shown.
///
/// Closing a socket that still holds unread input makes the OS reset the
/// connection (RST) instead of closing it, on Windows and Linux alike, and a
/// client that gets the reset can drop the Disconnect before showing it. So we
/// read the Login Start first, send the Disconnect, and let the client close
/// first (it does as soon as it reads the Disconnect), draining anything else it
/// sends. Closing second also means the TIME_WAIT left behind is on the client's
/// side, not on the server port Java is about to bind. A client that doesn't
/// close in time gets our FIN (`shutdown(Write)`) and one more short wait.
/// No linger option is set: our close is the default graceful one on both OSes.
/// With `shutdown` set the waits are skipped: the FIN goes out at once.
fn kick_gracefully(stream: &mut TcpStream, message: &str, shutdown: &AtomicBool) {
    let _ = stream.set_read_timeout(Some(LOGIN_START_TIMEOUT));
    let _ = skip_packet(stream, MAX_LOGIN_START);
    if stream
        .write_all(&build_login_disconnect_packet(message))
        .is_err()
    {
        return;
    }
    let _ = stream.flush();
    if wait_for_client_close(stream, CLIENT_CLOSE_WAIT, shutdown) {
        return;
    }
    let _ = stream.shutdown(Shutdown::Write);
    wait_for_client_close(stream, AFTER_SHUTDOWN_WAIT, shutdown);
}

/// Reads one length-prefixed packet of at most `max_len` bytes and drops it.
fn skip_packet(stream: &mut TcpStream, max_len: usize) -> Result<(), String> {
    let length = read_varint_from_stream(stream)?;
    let length = usize::try_from(length).map_err(|_| "Invalid packet length.".to_string())?;
    if length == 0 || length > max_len {
        return Err("Unexpected packet size.".to_string());
    }
    let mut body = vec![0_u8; length];
    stream.read_exact(&mut body).map_err(|err| err.to_string())
}

/// Reads (and drops) whatever the client still sends until it closes its end.
/// True when it did within `timeout`; false on a timeout, an error, a client
/// that keeps sending, or `shutdown` (checked between short reads).
fn wait_for_client_close(stream: &mut TcpStream, timeout: Duration, shutdown: &AtomicBool) -> bool {
    let deadline = Instant::now() + timeout;
    let mut buffer = [0_u8; 1024];
    let mut drained = 0_usize;
    loop {
        if shutdown.load(Ordering::Relaxed) {
            return false;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        // A zero read timeout is an error in std, not "return at once".
        if remaining.is_zero()
            || stream
                .set_read_timeout(Some(remaining.min(CLOSE_WAIT_SLICE)))
                .is_err()
        {
            return false;
        }
        match stream.read(&mut buffer) {
            Ok(0) => return true,
            Ok(read) => {
                drained += read;
                if drained > MAX_DRAIN_BYTES {
                    return false;
                }
            }
            // Windows reports a read timeout as TimedOut, Linux as WouldBlock.
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::Interrupted
                        | std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return false,
        }
    }
}

/// Reads a client Ping packet and echoes it back verbatim as the Pong.
fn echo_ping(stream: &mut TcpStream) {
    let Ok(length) = read_varint_from_stream(stream) else {
        return;
    };
    let Ok(length) = usize::try_from(length) else {
        return;
    };
    if length == 0 || length > 64 {
        return;
    }
    let mut body = vec![0_u8; length];
    if stream.read_exact(&mut body).is_ok() {
        // Re-frame the same [id=0x01][payload] body as the response.
        let _ = stream.write_all(&with_packet_length(&body));
        let _ = stream.flush();
    }
}

/// The wake relay's join hook: starts a sleeping server (on its own thread),
/// unless a start has taken it over already.
pub(in crate::app) fn wake_sleeping_server(
    processes: &Processes,
    app: &tauri::AppHandle,
    key: &str,
) {
    let params = processes.lock().ok().and_then(|guard| {
        let runtime = guard.get(key)?;
        matches!(runtime.state, LifecycleState::Sleeping).then(|| SleepListenerParams {
            key: key.to_string(),
            directory: runtime.directory.clone(),
            server_id: runtime.server_id.clone(),
            server_port: runtime.server_port,
            motd: runtime.sleep_motd.clone(),
            favicon: None,
            java_executable: runtime.java_executable.clone(),
            generation: runtime.generation,
        })
    });
    if let Some(params) = params {
        let (processes, app) = (processes.clone(), app.clone());
        std::thread::spawn(move || wake_server(&processes, &app, &params));
    }
}

/// Starts the real server, on its own thread while the listener keeps serving.
/// The start takes over this listener's shutdown flag from the sleeping entry
/// and flips it once it is ready to spawn Java (then waits for the port to free).
fn wake_server(processes: &Processes, app: &tauri::AppHandle, params: &SleepListenerParams) {
    emit_system_line(
        app,
        &params.directory,
        "A player is joining. Waking the server…",
    );

    if let Err(err) = super::super::commands::start_server_internal(
        params.directory.clone(),
        params.java_executable.clone(),
        processes.clone(),
        app.clone(),
    ) {
        // Couldn't wake. Only clean up if the map still holds *our* sleeping
        // runtime: when a concurrent start (e.g. the user clicking Start) won the
        // race, the error is "already running" and that runtime must survive.
        if let Some(mut removed) = remove_if_current(processes, &params.key, params.generation) {
            // Stop this listener (or relay) too: other holders of the flag may
            // outlive the entry, and a listener left running would keep kicking
            // players.
            removed.release_port_holders();
            removed.stop_public_access();
        }
        let replaced = processes
            .lock()
            .is_ok_and(|guard| guard.contains_key(&params.key));
        if !replaced {
            let _ = app.emit(
                "server-runtime-state",
                offline_state_event(params.directory.clone(), params.server_port),
            );
            playit::emit_tunnel_state(app, &params.directory, "offline", None, None);
        }
        emit_system_line(
            app,
            &params.directory,
            format!("Failed to wake server: {err}"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::support::testkit::join_like_a_client;
    use std::net::SocketAddr;
    use std::thread::JoinHandle;

    /// Serves one connection on a loopback port with `handle_connection`. The
    /// thread returns whether the client counted as a join, and how long the
    /// connection took to handle.
    fn serve_one(
        kick_message: &'static str,
        shutting_down: bool,
    ) -> (SocketAddr, JoinHandle<(bool, Duration)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let started = Instant::now();
            let mut joined = false;
            let shutdown = AtomicBool::new(shutting_down);
            let status = StatusInfo {
                motd: "Sleeping",
                favicon: None,
            };
            handle_connection(stream, status, kick_message, &shutdown, || {
                joined = true;
            });
            (joined, started.elapsed())
        });
        (address, server)
    }

    /// Pings like the multiplayer list does and returns the parsed status JSON.
    fn ping_status(status: StatusInfo<'static>) -> serde_json::Value {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let shutdown = AtomicBool::new(false);
            handle_connection(stream, status, "kick", &shutdown, || {});
        });

        let mut handshake = vec![0x00];
        handshake.extend(crate::app::support::mc_protocol::encode_varint(767));
        handshake.push(9);
        handshake.extend(b"localhost");
        handshake.extend(address.port().to_be_bytes());
        handshake.push(1); // next state: status
        let mut bytes = with_packet_length(&handshake);
        bytes.extend(with_packet_length(&[0x00])); // status request

        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.write_all(&bytes).unwrap();
        let length = read_varint_from_stream(&mut stream).unwrap() as usize;
        let mut packet = vec![0_u8; length];
        stream.read_exact(&mut packet).unwrap();
        drop(stream);
        server.join().unwrap();

        let mut cursor = 0;
        assert_eq!(
            crate::app::support::mc_protocol::read_varint_from_slice(&packet, &mut cursor).unwrap(),
            0x00
        );
        let json =
            crate::app::support::mc_protocol::read_string_from_slice(&packet, &mut cursor).unwrap();
        serde_json::from_str(&json).unwrap()
    }

    #[test]
    fn a_status_ping_carries_the_favicon_when_the_listener_has_one() {
        let favicon = "data:image/png;base64,iVBORw0KGgo=";
        let with = ping_status(StatusInfo {
            motd: "Nap",
            favicon: Some(favicon),
        });
        assert_eq!(with["favicon"], favicon);
        assert_eq!(with["description"]["text"], "Nap");

        let without = ping_status(StatusInfo {
            motd: "Nap",
            favicon: None,
        });
        assert!(without.get("favicon").is_none());
    }

    /// A minimal PNG header (signature + IHDR) of the given size.
    fn png_header(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        bytes
    }

    fn params_for(directory: &Path, motd: &str) -> SleepListenerParams {
        SleepListenerParams {
            key: "k".to_string(),
            directory: directory.to_string_lossy().to_string(),
            server_id: "id".to_string(),
            server_port: 25565,
            motd: motd.to_string(),
            favicon: None,
            java_executable: None,
            generation: 1,
        }
    }

    #[test]
    fn sleep_start_reads_the_motd_and_icon_saved_since_the_server_started() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("mserve.json"),
            r#"{"id":"srv","file":"server.jar","sleep_enabled":false,"sleep_idle_minutes":7,"sleep_motd":"  Edited while running"}"#,
        )
        .unwrap();
        let png = png_header(64, 64);
        std::fs::write(dir.path().join("server-icon.png"), &png).unwrap();

        // The runtime still carries the MOTD from when the server started.
        let mut params = params_for(dir.path(), "Old MOTD from start");
        params.refresh_from_disk();
        assert_eq!(params.motd, "  Edited while running");
        let favicon = params.favicon.expect("an icon on disk is a favicon");
        assert!(favicon.starts_with("data:image/png;base64,iVBORw0KGgo"));

        // The sleep toggle does not matter: the MOTD is used whenever it sleeps.
        let settings = SleepSettings::load(&params.directory).unwrap();
        assert_eq!(
            settings,
            SleepSettings {
                enabled: false,
                idle_minutes: 7,
                motd: "  Edited while running".to_string(),
            }
        );
    }

    #[test]
    fn sleep_start_without_an_icon_or_readable_config_keeps_what_it_has() {
        let dir = tempfile::tempdir().unwrap();
        // No mserve.json, no icon: the start's MOTD stays and there is no favicon.
        let mut params = params_for(dir.path(), "From start");
        params.favicon = Some("stale".to_string());
        params.refresh_from_disk();
        assert_eq!(params.motd, "From start");
        assert_eq!(params.favicon, None);

        // An icon that is not a 64x64 PNG is skipped as well, with no error.
        std::fs::write(dir.path().join("mserve.json"), r#"{"id":"srv"}"#).unwrap();
        std::fs::write(dir.path().join("server-icon.png"), png_header(32, 32)).unwrap();
        params.refresh_from_disk();
        assert_eq!(params.favicon, None);
        // A config without a MOTD falls back to the default one.
        assert_eq!(params.motd, DEFAULT_SLEEP_MOTD);
    }

    #[test]
    fn a_joining_client_reads_the_whole_kick_then_a_clean_close() {
        // Login (2) and transfer (3) alike.
        for next_state in [2, 3] {
            let (address, server) = serve_one("Waking up", false);
            let join = join_like_a_client(address, next_state, true);
            assert_eq!(join.disconnect_text.as_deref(), Some("Waking up"));
            assert!(
                join.closed_cleanly,
                "intent {next_state}: the connection was reset or never closed"
            );
            let (joined, _) = server.join().unwrap();
            assert!(joined);
        }
    }

    #[test]
    fn the_kick_is_done_as_soon_as_the_client_closes() {
        let (address, server) = serve_one("Waking up", false);
        let join = join_like_a_client(address, 2, false);
        assert_eq!(join.disconnect_text.as_deref(), Some("Waking up"));
        let (joined, elapsed) = server.join().unwrap();
        assert!(joined);
        // The client closed first, so the server didn't sit out its own wait.
        assert!(elapsed < CLIENT_CLOSE_WAIT, "took {elapsed:?}");
    }

    #[test]
    fn a_kick_during_the_handoff_skips_the_waits_but_still_closes_cleanly() {
        // The start wants the port back: the client still gets the whole kick
        // and a FIN, and the listener doesn't sit out the close wait.
        let (address, server) = serve_one("Waking up", true);
        let join = join_like_a_client(address, 2, true);
        assert_eq!(join.disconnect_text.as_deref(), Some("Waking up"));
        assert!(join.closed_cleanly);
        let (joined, elapsed) = server.join().unwrap();
        assert!(joined);
        assert!(elapsed < CLIENT_CLOSE_WAIT, "took {elapsed:?}");
    }

    #[test]
    fn waiting_for_the_listener_ends_once_its_thread_lets_go() {
        let flag = Arc::new(AtomicBool::new(false));
        let thread_flag = flag.clone();
        let listener = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(thread_flag);
        });
        let started = Instant::now();
        wait_for_listener_exit(&flag, Duration::from_secs(5));
        assert_eq!(Arc::strong_count(&flag), 1);
        assert!(started.elapsed() < Duration::from_secs(5));
        listener.join().unwrap();
        // Bounded when the thread never lets go.
        let _stuck = flag.clone();
        let started = Instant::now();
        wait_for_listener_exit(&flag, Duration::from_millis(100));
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn the_wake_message_carries_the_estimate() {
        assert_eq!(
            wake_message(45),
            "§eWaking the server up…\n§7Rejoin in about 45 seconds."
        );
        assert!(!wake_message(30).contains('\u{2014}'));
    }

    #[test]
    fn a_listener_nobody_can_stop_is_orphaned() {
        let flag = Arc::new(AtomicBool::new(false));
        assert!(listener_orphaned(&flag));
        let held_by_runtime = flag.clone();
        assert!(!listener_orphaned(&flag));
        drop(held_by_runtime);
        assert!(listener_orphaned(&flag));
    }

    #[test]
    fn wildcard_binds_are_probed_on_loopback() {
        assert_eq!(probe_host_for_bind("0.0.0.0"), "127.0.0.1");
        assert_eq!(probe_host_for_bind("::"), "127.0.0.1");
    }

    #[test]
    fn pinned_server_ip_is_probed_on_itself() {
        assert_eq!(probe_host_for_bind("192.168.1.10"), "192.168.1.10");
    }
}
