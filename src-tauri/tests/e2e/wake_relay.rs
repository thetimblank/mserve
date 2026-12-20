//! Seamless wake against a real Paper server: a join made while the server
//! sleeps wakes it, waits behind mserve's relay while it boots, then lands in
//! the world, and the server sees the player's own address (so `ban-ip` bans
//! the player, not the relay).
//!
//! Pinned to Paper 1.21.4 (protocol 769), the version the minimal login and
//! configuration client below speaks. Needs Java 21 or newer.

use super::jars::{download_cached, http_client, resolve_fill_build};
use super::server::{
    RunningServer, ServerDir, free_port, graceful_stop, java_executable, java_major,
    prepare_server_dir, spawn_server,
};
use mserve_lib::e2e_support::{E2eRelay, restore_after_relay, rewrite_for_relay};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const PAPER_VERSION: &str = "1.21.4";
const PROTOCOL: u32 = 769;
const PLAYER: &str = "E2EPlayer";
/// First boot generates a world, which can take a while on CI.
const HOLD_TIMEOUT: Duration = Duration::from_secs(170);
const STOP_TIMEOUT: Duration = Duration::from_secs(45);

fn varint(mut value: u32) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let mut byte = (value & 0x7F) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            return out;
        }
    }
}

fn read_varint(stream: &mut impl Read) -> Option<u32> {
    let mut result = 0u32;
    for shift in (0..35).step_by(7) {
        let mut byte = [0u8; 1];
        stream.read_exact(&mut byte).ok()?;
        result |= u32::from(byte[0] & 0x7F) << shift;
        if byte[0] & 0x80 == 0 {
            return Some(result);
        }
    }
    None
}

fn string(value: &str) -> Vec<u8> {
    let mut out = varint(value.len() as u32);
    out.extend_from_slice(value.as_bytes());
    out
}

fn send(stream: &mut TcpStream, id: u32, body: &[u8]) {
    let mut packet = varint(id);
    packet.extend_from_slice(body);
    let mut framed = varint(packet.len() as u32);
    framed.extend(packet);
    stream.write_all(&framed).expect("send a packet");
}

/// One uncompressed packet: (id, body).
fn receive(stream: &mut TcpStream) -> Option<(u32, Vec<u8>)> {
    let length = read_varint(stream)? as usize;
    let mut packet = vec![0u8; length];
    stream.read_exact(&mut packet).ok()?;
    let mut cursor = &packet[..];
    let id = read_varint(&mut cursor)?;
    Some((id, cursor.to_vec()))
}

/// Connects from `127.0.0.2` when the OS allows it, so the address the server
/// sees can't be the relay's own loopback address by accident.
fn connect(relay: SocketAddr) -> TcpStream {
    use socket2::{Domain, Socket, Type};
    let from = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2)), 0);
    let socket = Socket::new(Domain::IPV4, Type::STREAM, None).expect("a socket");
    if socket.bind(&from.into()).is_ok() && socket.connect(&relay.into()).is_ok() {
        return socket.into();
    }
    TcpStream::connect(relay).expect("connect to the relay")
}

/// Joins as an offline-mode player and plays through login and configuration
/// until the first packet of the play state arrives. Returns the connection
/// (the player stays online while it is open) and the player's address.
/// Panics with the server's reason when it disconnects the player.
fn join_until_in_world(relay: SocketAddr) -> (TcpStream, SocketAddr) {
    let mut stream = connect(relay);
    let client = stream.local_addr().expect("the client's address");
    stream
        .set_read_timeout(Some(HOLD_TIMEOUT + Duration::from_secs(30)))
        .unwrap();

    let mut handshake = varint(PROTOCOL);
    handshake.extend(string("localhost"));
    handshake.extend(relay.port().to_be_bytes());
    handshake.extend(varint(2));
    send(&mut stream, 0x00, &handshake);
    let mut login_start = string(PLAYER);
    login_start.extend([0u8; 16]);
    send(&mut stream, 0x00, &login_start);

    let disconnected = |body: &[u8]| -> ! {
        panic!(
            "[e2e:seamless-wake] the server disconnected the player: {}",
            String::from_utf8_lossy(body)
        )
    };
    // Login.
    loop {
        let (id, body) = receive(&mut stream).expect("a login packet");
        match id {
            0x00 => disconnected(&body),
            0x02 => {
                send(&mut stream, 0x03, &[]); // Login Acknowledged
                break;
            }
            0x03 => panic!("[e2e:seamless-wake] compression is on; the case sets it off"),
            0x04 => {
                // Login plugin request: answer "not understood".
                let mut cursor = &body[..];
                let message_id = read_varint(&mut cursor).unwrap();
                let mut reply = varint(message_id);
                reply.push(0);
                send(&mut stream, 0x02, &reply);
            }
            _ => {}
        }
    }
    // Configuration.
    loop {
        let (id, body) = receive(&mut stream).expect("a configuration packet");
        match id {
            0x02 => disconnected(&body),
            0x03 => {
                send(&mut stream, 0x03, &[]); // Acknowledge Finish Configuration
                break;
            }
            0x04 => send(&mut stream, 0x04, &body), // Keep Alive
            0x05 => send(&mut stream, 0x05, &body), // Ping -> Pong
            0x0E => send(&mut stream, 0x07, &varint(0)), // Known Packs: none
            _ => {}
        }
    }
    // Play: the first packet (Login) means the player is in the world.
    receive(&mut stream).expect("the first play packet");
    (stream, client)
}

fn wait_for(what: &str, timeout: Duration, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + timeout;
    while !check() {
        assert!(Instant::now() < deadline, "[e2e:seamless-wake] {what}");
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[test]
#[ignore = "real-server E2E; run with --ignored"]
fn a_join_while_asleep_lands_in_the_world_with_the_players_address() {
    let _serial = super::serial_guard();
    let case = "seamless-wake";
    let Some(java) = java_executable() else {
        skip_or_fail!(case, "no JVM (set MSERVE_E2E_JAVA or JAVA_HOME)");
    };
    if java_major(&java).is_some_and(|major| major < 21) {
        skip_or_fail!(case, "Paper {PAPER_VERSION} needs Java 21 or newer");
    }
    let client = http_client();
    let (url, name) = resolve_fill_build(&client, "paper", PAPER_VERSION);
    let jar = download_cached(&client, &url, &name);

    let server_dir = prepare_server_dir(case, "network-compression-threshold=-1\n");
    let public_port = server_dir.game_port;
    let internal_port = free_port();
    rewrite_for_relay(&server_dir.dir, PAPER_VERSION, public_port, internal_port)
        .expect("point the server at the relay");

    let woke = Arc::new(AtomicBool::new(false));
    let relay = {
        let woke = Arc::clone(&woke);
        E2eRelay::bind_sleeping(
            "127.0.0.1",
            public_port,
            HOLD_TIMEOUT,
            Box::new(move || woke.store(true, Ordering::SeqCst)),
        )
        .expect("bind the relay")
    };
    let relay_address = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), public_port);
    let player = std::thread::spawn(move || join_until_in_world(relay_address));

    // The join wakes the "sleeping" server: boot Paper behind the relay.
    wait_for(
        "the join never woke the server",
        Duration::from_secs(20),
        || woke.load(Ordering::SeqCst),
    );
    let dir = server_dir.dir.clone();
    let mut server: RunningServer = spawn_server(
        &java,
        &jar,
        ServerDir {
            dir: server_dir.dir,
            game_port: internal_port,
            rcon_port: server_dir.rcon_port,
            rcon_password: server_dir.rcon_password,
        },
        case,
    );
    relay.start_backend(SocketAddr::new(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        internal_port,
    ));

    // Kept open: `ban-ip <name>` needs the player online.
    let (_connection, client_address) = match player.join() {
        Ok(joined) => joined,
        Err(panic) => {
            if server.java_too_old() {
                skip_or_fail!(case, "host JVM is too old to run this jar");
            }
            std::panic::resume_unwind(panic);
        }
    };
    let client_ip = client_address.ip().to_string();
    eprintln!("[e2e:{case}] in the world from {client_address}");

    // Paper names the player's own address, from the PROXY header.
    wait_for(
        "the server never logged the player in",
        Duration::from_secs(20),
        || server.logs().contains(&format!("{PLAYER}[/{client_ip}:")),
    );
    let banned = server
        .rcon(&format!("ban-ip {PLAYER}"))
        .expect("ban-ip over RCON");
    assert!(
        banned.contains(&client_ip),
        "[{case}] ban-ip should ban the player's address {client_ip}, got {banned:?}"
    );

    assert!(
        graceful_stop(&mut server, STOP_TIMEOUT),
        "[{case}] did not stop"
    );
    relay.shutdown();
    assert!(restore_after_relay(&dir).expect("put the files back"));
    let properties = std::fs::read_to_string(dir.join("server.properties")).unwrap();
    assert!(properties.contains(&format!("server-port={public_port}")));
    assert!(!properties.contains("server-ip=127.0.0.1"));
}
