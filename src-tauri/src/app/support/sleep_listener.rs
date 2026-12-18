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
//! std sockets only (no async) so it builds identically on Windows and Linux.

use super::super::{LifecycleState, ServerRuntime, TelemetrySample};
use super::mc_protocol::{
    build_login_disconnect_packet, build_status_packet, build_status_response_json, read_handshake,
    read_varint_from_stream, with_packet_length,
};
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
fn wake_message(estimate_secs: u32) -> String {
    format!("§eWaking the server up…\n§7Rejoin in about {estimate_secs} seconds.")
}

/// Everything the listener needs to serve pings and wake the server.
pub(in crate::app) struct SleepListenerParams {
    pub key: String,
    pub directory: String,
    pub server_id: String,
    pub server_port: u16,
    pub motd: String,
    pub java_executable: Option<String>,
    pub generation: u64,
}

/// Binds the wake listener and starts its accept loop on a background thread.
/// Returns a shutdown flag: flip it (and let the port free) to stop the listener.
pub(in crate::app) fn spawn_sleep_listener(
    processes: Processes,
    app: tauri::AppHandle,
    params: SleepListenerParams,
) -> Result<Arc<AtomicBool>, String> {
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
pub(super) fn resolve_bind_host(directory: &Path) -> String {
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
                handle_connection(stream, &params.motd, &kick_message, shutdown, || {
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
fn record_sleeping_sample(server_id: &str) {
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

/// Serves one client: a status ping gets the sleeping MOTD; a login (or
/// transfer) attempt calls `on_join`, then gets kicked with `kick_message`.
/// Once `shutdown` is set, the kick stops waiting for the client so the listener
/// can free the port.
fn handle_connection(
    mut stream: TcpStream,
    motd: &str,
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
            let json = build_status_response_json(motd, handshake.protocol_version);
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
            // Stop this listener too: other holders of the flag may outlive the
            // entry, and a listener left running would keep kicking players.
            if let Some(flag) = removed.sleep_stop.take() {
                flag.store(true, Ordering::Relaxed);
            }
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
            handle_connection(stream, "Sleeping", kick_message, &shutdown, || {
                joined = true;
            });
            (joined, started.elapsed())
        });
        (address, server)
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
