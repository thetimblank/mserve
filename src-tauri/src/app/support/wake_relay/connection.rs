//! One connection to the relay: relayed to the server, answered with the
//! sleeping or waking status, or held until the server is up.

use super::super::mc_protocol::{
    MAX_HANDSHAKE_LENGTH, build_login_disconnect_packet, build_named_status_response_json,
    build_status_packet, encode_varint, parse_handshake, proxy_v2_header, proxy_v2_local_header,
    read_varint_from_slice, with_packet_length,
};
use super::super::sleep_listener::wake_message;
use super::{Inner, RelayPhase};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout, timeout_at};

/// How long a client gets to send its handshake (and a ping its next packet).
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(3);
/// How long a joining client gets to send its Login Start after the handshake.
const LOGIN_START_TIMEOUT: Duration = Duration::from_secs(1);
/// Largest Login Start read (1.19 to 1.19.2 add a key and signature).
const MAX_LOGIN_START: usize = 4096;
/// The most a held client may send before the server is up.
const MAX_HELD_BYTES: usize = 64 * 1024;
/// How long connecting to the server may take.
const BACKEND_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// How long the readiness ping may take.
const READY_PING_TIMEOUT: Duration = Duration::from_secs(2);
/// Largest status response read (the protocol's packet limit).
const MAX_STATUS_RESPONSE: usize = 2_097_151;
/// How long a kicked client gets to close its end after reading the Disconnect.
const CLIENT_CLOSE_WAIT: Duration = Duration::from_millis(1500);
/// After we close our sending side, how long to keep reading from a client that
/// still hasn't closed.
const AFTER_SHUTDOWN_WAIT: Duration = Duration::from_millis(500);
/// Bytes read (and dropped) at most while waiting for a kicked client to close.
const MAX_DRAIN_BYTES: usize = 16 * 1024;

/// Reads one length-prefixed packet, appending its raw bytes to `raw` (they are
/// replayed to the server later) and returning its body.
async fn read_frame(
    stream: &mut TcpStream,
    raw: &mut Vec<u8>,
    max_len: usize,
) -> Result<Vec<u8>, String> {
    let start = raw.len();
    loop {
        let byte = stream.read_u8().await.map_err(|err| err.to_string())?;
        raw.push(byte);
        if byte & 0x80 == 0 {
            break;
        }
        if raw.len() - start >= 5 {
            return Err("VarInt is too big.".to_string());
        }
    }
    let mut cursor = 0;
    let length = read_varint_from_slice(&raw[start..], &mut cursor)?;
    let length = usize::try_from(length).map_err(|_| "Invalid packet length.".to_string())?;
    if length == 0 || length > max_len {
        return Err("Unexpected packet size.".to_string());
    }
    let mut body = vec![0_u8; length];
    stream
        .read_exact(&mut body)
        .await
        .map_err(|err| err.to_string())?;
    raw.extend_from_slice(&body);
    Ok(body)
}

/// Serves one accepted connection.
pub(super) async fn serve(mut client: TcpStream, peer: SocketAddr, inner: Arc<Inner>) {
    let accepted = Instant::now();
    let _ = client.set_nodelay(true);
    match inner.phase() {
        RelayPhase::Online => {
            forward(&mut client, peer, &inner, Vec::new()).await;
            return;
        }
        RelayPhase::Closed => return,
        RelayPhase::Sleeping | RelayPhase::Starting => {}
    }

    let mut buffered = Vec::new();
    let handshake = timeout(
        CONNECTION_TIMEOUT,
        read_frame(&mut client, &mut buffered, MAX_HANDSHAKE_LENGTH),
    )
    .await;
    let Ok(Ok(body)) = handshake else {
        return;
    };
    let Ok(handshake) = parse_handshake(&body) else {
        return;
    };
    match handshake.next_state {
        1 => serve_status(client, peer, &inner, buffered, handshake.protocol_version).await,
        // Login (2) or transfer (3).
        2 | 3 => serve_join(client, peer, &inner, buffered, accepted).await,
        _ => {}
    }
}

/// A status ping: relayed once the server is up, else answered here.
async fn serve_status(
    mut client: TcpStream,
    peer: SocketAddr,
    inner: &Inner,
    mut buffered: Vec<u8>,
    protocol_version: i32,
) {
    let phase = inner.phase();
    match phase {
        RelayPhase::Online => {
            forward(&mut client, peer, inner, buffered).await;
            return;
        }
        RelayPhase::Closed => return,
        RelayPhase::Sleeping | RelayPhase::Starting => {}
    }
    // The status request: [len=1][id=0x00].
    if !matches!(
        timeout(CONNECTION_TIMEOUT, read_frame(&mut client, &mut buffered, 16)).await,
        Ok(Ok(body)) if body == [0x00]
    ) {
        return;
    }
    let (version_name, motd, favicon) = inner.status(phase);
    let json = build_named_status_response_json(
        &version_name,
        &motd,
        protocol_version,
        favicon.as_deref(),
    );
    if client.write_all(&build_status_packet(&json)).await.is_err() {
        return;
    }
    // The ping ([id=0x01][long]) comes back as the pong, so the list shows a latency.
    let mut raw = Vec::new();
    if let Ok(Ok(body)) = timeout(CONNECTION_TIMEOUT, read_frame(&mut client, &mut raw, 64)).await
        && body.first() == Some(&0x01)
    {
        let _ = client.write_all(&with_packet_length(&body)).await;
        let _ = client.flush().await;
    }
}

enum Held {
    Ready,
    Gone,
    Kick,
}

/// A join: relayed once the server is up. While it sleeps or boots, the join is
/// held (starting the wake if it sleeps), then relayed, or kicked after the
/// hold timeout.
async fn serve_join(
    mut client: TcpStream,
    peer: SocketAddr,
    inner: &Inner,
    mut buffered: Vec<u8>,
    accepted: Instant,
) {
    // Real clients send the Login Start with the handshake; read it so the
    // kick, if it comes to that, isn't reset by unread data.
    let _ = timeout(
        LOGIN_START_TIMEOUT,
        read_frame(&mut client, &mut buffered, MAX_LOGIN_START),
    )
    .await;

    if inner.begin_wake() {
        inner.hooks.wake();
    }
    let held = hold(
        &mut client,
        inner,
        &mut buffered,
        accepted + inner.hold_timeout,
    )
    .await;
    match held {
        Held::Gone => {}
        Held::Ready => {
            if !forward(&mut client, peer, inner, buffered).await {
                kick(client, &wake_message(inner.remaining_secs())).await;
            }
        }
        Held::Kick => kick(client, &wake_message(inner.remaining_secs())).await,
    }
}

/// Waits until the server is up, the client leaves, or `deadline`. Anything the
/// client sends meanwhile is kept for the server.
async fn hold(
    client: &mut TcpStream,
    inner: &Inner,
    buffered: &mut Vec<u8>,
    deadline: Instant,
) -> Held {
    let mut phase = inner.phase.subscribe();
    let mut chunk = [0_u8; 1024];
    loop {
        match *phase.borrow_and_update() {
            RelayPhase::Online => return Held::Ready,
            RelayPhase::Closed => return Held::Kick,
            RelayPhase::Sleeping | RelayPhase::Starting => {}
        }
        tokio::select! {
            changed = phase.changed() => {
                if changed.is_err() {
                    return Held::Kick;
                }
            }
            read = client.read(&mut chunk) => match read {
                Ok(0) | Err(_) => return Held::Gone,
                Ok(count) => {
                    buffered.extend_from_slice(&chunk[..count]);
                    if buffered.len() > MAX_HELD_BYTES {
                        return Held::Gone;
                    }
                }
            },
            () = tokio::time::sleep_until(deadline) => return Held::Kick,
        }
    }
}

/// Connects to the server, opens with a PROXY v2 header carrying the player's
/// address and the bytes read so far, then relays both ways until either side
/// closes. False when the server couldn't be reached.
async fn forward(
    client: &mut TcpStream,
    peer: SocketAddr,
    inner: &Inner,
    buffered: Vec<u8>,
) -> bool {
    let Some(backend) = inner.backend() else {
        return false;
    };
    let Ok(Ok(mut server)) = timeout(BACKEND_CONNECT_TIMEOUT, TcpStream::connect(backend)).await
    else {
        return false;
    };
    let _ = server.set_nodelay(true);
    let destination = client.local_addr().unwrap_or(backend);
    let mut opening = proxy_v2_header(peer, destination);
    opening.extend_from_slice(&buffered);
    if server.write_all(&opening).await.is_err() {
        return false;
    }
    let _ = tokio::io::copy_bidirectional(client, &mut server).await;
    true
}

/// Disconnects a joining client with `message` so that it is shown: send it,
/// let the client close first, and only then close (see the sleep listener's
/// `kick_gracefully` for why).
async fn kick(mut client: TcpStream, message: &str) {
    if client
        .write_all(&build_login_disconnect_packet(message))
        .await
        .is_err()
    {
        return;
    }
    let _ = client.flush().await;
    if wait_for_close(&mut client, CLIENT_CLOSE_WAIT).await {
        return;
    }
    let _ = client.shutdown().await;
    wait_for_close(&mut client, AFTER_SHUTDOWN_WAIT).await;
}

/// Reads (and drops) what the client still sends until it closes. True when it
/// did within `wait`.
async fn wait_for_close(client: &mut TcpStream, wait: Duration) -> bool {
    let deadline = Instant::now() + wait;
    let mut buffer = [0_u8; 1024];
    let mut drained = 0_usize;
    loop {
        match timeout_at(deadline, client.read(&mut buffer)).await {
            Ok(Ok(0)) => return true,
            Ok(Ok(count)) => {
                drained += count;
                if drained > MAX_DRAIN_BYTES {
                    return false;
                }
            }
            Ok(Err(_)) | Err(_) => return false,
        }
    }
}

/// Whether the server at `backend` answers a status ping, sent the way the
/// relay connects (with a PROXY v2 LOCAL header). This is the readiness check:
/// Minecraft binds its port before it is ready to serve players.
pub(super) async fn answers_status(backend: SocketAddr) -> bool {
    let ping = async {
        let mut stream = TcpStream::connect(backend).await.ok()?;
        let host = backend.ip().to_string();
        let mut handshake = vec![0x00];
        handshake.extend_from_slice(&encode_varint(754));
        handshake.extend_from_slice(&encode_varint(host.len() as i32));
        handshake.extend_from_slice(host.as_bytes());
        handshake.extend_from_slice(&backend.port().to_be_bytes());
        handshake.extend_from_slice(&encode_varint(1));
        let mut opening = proxy_v2_local_header();
        opening.extend_from_slice(&with_packet_length(&handshake));
        opening.extend_from_slice(&with_packet_length(&[0x00]));
        stream.write_all(&opening).await.ok()?;
        let mut raw = Vec::new();
        let body = read_frame(&mut stream, &mut raw, MAX_STATUS_RESPONSE)
            .await
            .ok()?;
        (body.first() == Some(&0x00)).then_some(())
    };
    matches!(timeout(READY_PING_TIMEOUT, ping).await, Ok(Some(())))
}
