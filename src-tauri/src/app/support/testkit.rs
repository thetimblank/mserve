//! Test-only fake Minecraft server. Speaks just enough of the Server List Ping
//! and Source RCON protocols to drive the telemetry pipeline (probe → SLP →
//! RCON TPS) deterministically, without a JVM or a real server jar.
//!
//! Bound to loopback on an ephemeral port. Handler threads are detached and idle
//! on a blocking `accept()` for the (short) lifetime of the test process.
#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use tokio::net::TcpSocket;

/// Writes an mserve.json for a server of this provider and Minecraft version,
/// launched with `custom_flags`.
pub(in crate::app) fn write_server(
    directory: &Path,
    provider: &str,
    minecraft_version: &str,
    custom_flags: &[&str],
) {
    let config = serde_json::json!({
        "id": "srv-test",
        "file": "server.jar",
        "custom_flags": custom_flags,
        "provider": {
            "name": provider,
            "file": "server.jar",
            "provider_version": "1",
            "minecraft_version": minecraft_version,
            "jdk_versions": [21],
            "supported_telemetry": [],
            "stable": true,
        }
    });
    std::fs::write(directory.join("mserve.json"), config.to_string()).unwrap();
}

/// Makes `path` read-only so that `write` is refused, then checks that the file
/// is unchanged and nothing was left next to it.
// The test's own file: making it writable again doesn't widen access to anything.
#[allow(clippy::permissions_set_readonly_false)]
pub(in crate::app) fn assert_a_refused_write_keeps(
    path: &Path,
    write: impl FnOnce() -> Result<(), String>,
) {
    let entries = || std::fs::read_dir(path.parent().unwrap()).unwrap().count();
    let (before, count) = (std::fs::read(path).unwrap(), entries());
    let mut permissions = std::fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(path, permissions.clone()).unwrap();

    let result = write();

    permissions.set_readonly(false);
    std::fs::set_permissions(path, permissions).unwrap();
    assert!(result.is_err());
    assert_eq!(std::fs::read(path).unwrap(), before);
    assert_eq!(entries(), count);
}

/// How the fake server should behave for a single test.
#[derive(Clone)]
pub(in crate::app) struct FakeServerConfig {
    pub players_online: u32,
    pub players_max: u32,
    pub version: String,
    /// `None` makes the server proxy-like: it answers SLP but exposes no RCON.
    pub rcon_password: Option<String>,
    /// Reply to the Paper-style `tps` command, if any.
    pub tps_response: Option<String>,
    /// Reply to the vanilla `tick query` command, if any.
    pub tick_query_response: Option<String>,
    /// Extra RCON command → reply pairs (unknown commands reply with "").
    pub commands: Vec<(String, String)>,
}

impl Default for FakeServerConfig {
    fn default() -> Self {
        FakeServerConfig {
            players_online: 0,
            players_max: 20,
            version: "1.21".to_string(),
            rcon_password: Some("secret".to_string()),
            tps_response: Some("TPS from last 1m, 5m, 15m: 20.0, 20.0, 19.9".to_string()),
            tick_query_response: None,
            commands: Vec::new(),
        }
    }
}

pub(in crate::app) struct FakeMinecraftServer {
    pub host: String,
    pub game_port: u16,
    pub rcon_port: Option<u16>,
    /// Every command the fake server executed over RCON, in order.
    pub rcon_commands: Arc<Mutex<Vec<String>>>,
    /// RCON connections accepted so far (a real server logs each one).
    pub rcon_connections: Arc<AtomicUsize>,
}

impl FakeMinecraftServer {
    /// How many RCON connections the server has accepted.
    pub(in crate::app) fn rcon_connection_count(&self) -> usize {
        self.rcon_connections.load(Ordering::SeqCst)
    }
}

impl FakeMinecraftServer {
    pub(in crate::app) fn start(config: FakeServerConfig) -> Self {
        let game_listener = TcpListener::bind("127.0.0.1:0").expect("bind game port");
        let game_port = game_listener.local_addr().unwrap().port();

        let slp_json = build_status_json(&config);
        let rcon_commands = Arc::new(Mutex::new(Vec::new()));
        let rcon_connections = Arc::new(AtomicUsize::new(0));
        thread::spawn(move || {
            for stream in game_listener.incoming() {
                let Ok(stream) = stream else { continue };
                let json = slp_json.clone();
                thread::spawn(move || handle_slp(stream, &json));
            }
        });

        let rcon_port = config.rcon_password.as_ref().map(|password| {
            let rcon_listener = TcpListener::bind("127.0.0.1:0").expect("bind rcon port");
            let port = rcon_listener.local_addr().unwrap().port();
            let password = password.clone();
            let mut commands: HashMap<String, String> = HashMap::new();
            if let Some(tps) = config.tps_response.clone() {
                commands.insert("tps".to_string(), tps);
            }
            if let Some(tick) = config.tick_query_response.clone() {
                commands.insert("tick query".to_string(), tick);
            }
            commands.extend(config.commands.iter().cloned());
            let received = rcon_commands.clone();
            let accepted = rcon_connections.clone();
            thread::spawn(move || {
                for stream in rcon_listener.incoming() {
                    let Ok(stream) = stream else { continue };
                    accepted.fetch_add(1, Ordering::SeqCst);
                    let password = password.clone();
                    let commands = commands.clone();
                    let received = received.clone();
                    thread::spawn(move || handle_rcon(stream, &password, &commands, &received));
                }
            });
            port
        });

        FakeMinecraftServer {
            host: "127.0.0.1".to_string(),
            game_port,
            rcon_port,
            rcon_commands,
            rcon_connections,
        }
    }
}

/// A loopback port that refuses connections for as long as this value lives. The
/// socket is bound but never listens, so the OS cannot hand the port to another
/// test in the meantime.
pub(in crate::app) struct ClosedPort {
    pub port: u16,
    _socket: TcpSocket,
}

impl ClosedPort {
    pub(in crate::app) fn reserve() -> Self {
        let socket = TcpSocket::new_v4().expect("create socket");
        socket
            .bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .expect("bind closed port");
        ClosedPort {
            port: socket.local_addr().unwrap().port(),
            _socket: socket,
        }
    }
}

fn build_status_json(config: &FakeServerConfig) -> String {
    format!(
        r#"{{"version":{{"name":"{}","protocol":754}},"players":{{"online":{},"max":{}}},"description":"fake"}}"#,
        config.version, config.players_online, config.players_max
    )
}

fn encode_varint(value: i32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut unsigned = value as u32;
    loop {
        let mut byte = (unsigned & 0x7F) as u8;
        unsigned >>= 7;
        if unsigned != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if unsigned == 0 {
            break;
        }
    }
    out
}

fn read_varint(stream: &mut TcpStream) -> Option<i32> {
    let mut result = 0_i32;
    let mut shift = 0;
    loop {
        if shift >= 35 {
            return None;
        }
        let mut byte = [0u8; 1];
        stream.read_exact(&mut byte).ok()?;
        result |= ((byte[0] & 0x7F) as i32) << shift;
        if byte[0] & 0x80 == 0 {
            return Some(result);
        }
        shift += 7;
    }
}

fn read_n(stream: &mut TcpStream, n: usize) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; n];
    stream.read_exact(&mut buf).ok()?;
    Some(buf)
}

fn handle_slp(mut stream: TcpStream, json: &str) {
    // Handshake packet (length-prefixed) — read and discard.
    let Some(len) = read_varint(&mut stream) else {
        return;
    };
    if len < 0 || read_n(&mut stream, len as usize).is_none() {
        return;
    }
    // Status request packet — read and discard.
    let Some(len) = read_varint(&mut stream) else {
        return;
    };
    if len < 0 || read_n(&mut stream, len as usize).is_none() {
        return;
    }

    // Status response: [packet_id=0][varint(json_len)][json].
    let mut payload = vec![0x00u8];
    payload.extend_from_slice(&encode_varint(json.len() as i32));
    payload.extend_from_slice(json.as_bytes());

    let mut packet = encode_varint(payload.len() as i32);
    packet.extend_from_slice(&payload);
    let _ = stream.write_all(&packet);
    let _ = stream.flush();
}

const RCON_AUTH: i32 = 3;
const RCON_EXEC: i32 = 2;
const RCON_RESPONSE: i32 = 0;
const RCON_AUTH_RESPONSE: i32 = 2;

fn write_rcon_packet(stream: &mut TcpStream, id: i32, packet_type: i32, body: &str) {
    let body_bytes = body.as_bytes();
    let length = (4 + 4 + body_bytes.len() + 2) as i32;
    let mut packet = Vec::with_capacity(4 + length as usize);
    packet.extend_from_slice(&length.to_le_bytes());
    packet.extend_from_slice(&id.to_le_bytes());
    packet.extend_from_slice(&packet_type.to_le_bytes());
    packet.extend_from_slice(body_bytes);
    packet.push(0);
    packet.push(0);
    let _ = stream.write_all(&packet);
    let _ = stream.flush();
}

fn handle_rcon(
    mut stream: TcpStream,
    password: &str,
    commands: &HashMap<String, String>,
    received: &Mutex<Vec<String>>,
) {
    loop {
        let mut length_buf = [0u8; 4];
        if stream.read_exact(&mut length_buf).is_err() {
            return;
        }
        let length = i32::from_le_bytes(length_buf);
        if !(10..=8192).contains(&length) {
            return;
        }
        let Some(buf) = read_n(&mut stream, length as usize) else {
            return;
        };
        let id = i32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        let packet_type = i32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
        let body = String::from_utf8_lossy(&buf[8..buf.len().saturating_sub(2)]).to_string();

        match packet_type {
            RCON_AUTH => {
                let reply_id = if body == password { id } else { -1 };
                write_rcon_packet(&mut stream, reply_id, RCON_AUTH_RESPONSE, "");
            }
            RCON_EXEC => {
                if let Ok(mut received) = received.lock() {
                    received.push(body.clone());
                }
                let response = commands.get(body.as_str()).cloned().unwrap_or_default();
                write_rcon_packet(&mut stream, id, RCON_RESPONSE, &response);
            }
            _ => return,
        }
    }
}

/// What a fake player saw when it tried to join (see [`join_like_a_client`]).
pub(in crate::app) struct JoinAttempt {
    /// The chat-JSON `text` of the login Disconnect, if a whole one arrived.
    pub disconnect_text: Option<String>,
    /// The server closed the connection normally (FIN) after the Disconnect.
    /// `false` for a reset or a server that never closed.
    pub closed_cleanly: bool,
}

/// Joins like a Minecraft client: handshake with `next_state` (2 = login,
/// 3 = transfer) and a Login Start sent together, then reads the whole login
/// Disconnect packet. With `wait_for_close`, keeps the connection open and waits
/// (up to 5 s) for the server to close it; otherwise the client closes at once,
/// like a real client does after a Disconnect.
pub(in crate::app) fn join_like_a_client(
    address: SocketAddr,
    next_state: i32,
    wait_for_close: bool,
) -> JoinAttempt {
    fn string(value: &str) -> Vec<u8> {
        let mut out = encode_varint(value.len() as i32);
        out.extend_from_slice(value.as_bytes());
        out
    }
    fn framed(payload: Vec<u8>) -> Vec<u8> {
        let mut out = encode_varint(payload.len() as i32);
        out.extend(payload);
        out
    }

    let mut handshake = encode_varint(0x00);
    handshake.extend(encode_varint(767)); // 1.21
    handshake.extend(string("localhost"));
    handshake.extend(address.port().to_be_bytes());
    handshake.extend(encode_varint(next_state));
    // Login Start (1.20.2+): name + player UUID.
    let mut login_start = encode_varint(0x00);
    login_start.extend(string("Steve"));
    login_start.extend([0x42_u8; 16]);
    let mut bytes = framed(handshake);
    bytes.extend(framed(login_start));

    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    stream.write_all(&bytes).unwrap();

    let disconnect_text = read_varint(&mut stream)
        .and_then(|len| read_n(&mut stream, usize::try_from(len).ok()?))
        .and_then(|packet| {
            // [id=0x00][String reason]: one-byte id, then the VarInt-prefixed JSON.
            let (&id, mut rest) = packet.split_first()?;
            if id != 0x00 {
                return None;
            }
            let mut len = 0_usize;
            let mut shift = 0;
            loop {
                let (&byte, tail) = rest.split_first()?;
                rest = tail;
                len |= usize::from(byte & 0x7F) << shift;
                if byte & 0x80 == 0 {
                    break;
                }
                shift += 7;
                if shift > 28 {
                    return None;
                }
            }
            let json = std::str::from_utf8(rest.get(..len)?).ok()?;
            let reason: serde_json::Value = serde_json::from_str(json).ok()?;
            reason["text"].as_str().map(str::to_string)
        });

    let closed_cleanly = if wait_for_close {
        let mut rest = [0_u8; 64];
        matches!(stream.read(&mut rest), Ok(0))
    } else {
        false
    };
    JoinAttempt {
        disconnect_text,
        closed_cleanly,
    }
}
