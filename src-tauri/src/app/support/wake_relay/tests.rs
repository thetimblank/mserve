//! The relay against a fake Paper server that reads PROXY v2 headers.

use super::*;
use crate::app::support::mc_protocol::{
    encode_varint, read_string_from_slice, read_varint_from_slice, read_varint_from_stream,
    with_packet_length,
};
use crate::app::support::telemetry::collect_status_ping_via;
use crate::app::support::testkit::join_like_a_client;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::OnceLock;
use std::sync::atomic::AtomicUsize;

/// What the fake server saw on one connection.
#[derive(Debug, Clone)]
struct Seen {
    /// `None` for a LOCAL header (mserve's own ping).
    source: Option<SocketAddr>,
    next_state: i32,
    /// Everything after the PROXY header, as sent.
    bytes_after_header: Vec<u8>,
}

/// A Paper-like server with `proxy-protocol` on: every connection must open
/// with a PROXY v2 header, or it is dropped.
struct FakePaper {
    address: SocketAddr,
    seen: Arc<Mutex<Vec<Seen>>>,
}

fn read_proxy_header(stream: &mut TcpStream) -> Option<Option<SocketAddr>> {
    let mut fixed = [0_u8; 16];
    stream.read_exact(&mut fixed).ok()?;
    if fixed[..12]
        != [
            0x0D, 0x0A, 0x0D, 0x0A, 0x00, 0x0D, 0x0A, 0x51, 0x55, 0x49, 0x54, 0x0A,
        ]
    {
        return None;
    }
    let length = usize::from(u16::from_be_bytes([fixed[14], fixed[15]]));
    let mut addresses = vec![0_u8; length];
    stream.read_exact(&mut addresses).ok()?;
    match (fixed[12], fixed[13]) {
        (0x20, _) => Some(None),
        (0x21, 0x11) => {
            let ip =
                std::net::Ipv4Addr::new(addresses[0], addresses[1], addresses[2], addresses[3]);
            let port = u16::from_be_bytes([addresses[8], addresses[9]]);
            Some(Some(SocketAddr::new(IpAddr::V4(ip), port)))
        }
        _ => None,
    }
}

fn read_frame(stream: &mut TcpStream, raw: &mut Vec<u8>) -> Option<Vec<u8>> {
    let length = usize::try_from(read_varint_from_stream(stream).ok()?).ok()?;
    let mut body = vec![0_u8; length];
    stream.read_exact(&mut body).ok()?;
    raw.extend(encode_varint(length as i32));
    raw.extend_from_slice(&body);
    Some(body)
}

fn status_packet(json: &str) -> Vec<u8> {
    let mut payload = encode_varint(0x00);
    payload.extend(encode_varint(json.len() as i32));
    payload.extend_from_slice(json.as_bytes());
    with_packet_length(&payload)
}

impl FakePaper {
    fn start() -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let record = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let record = record.clone();
                std::thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let Some(source) = read_proxy_header(&mut stream) else {
                        return;
                    };
                    let mut raw = Vec::new();
                    let Some(handshake) = read_frame(&mut stream, &mut raw) else {
                        return;
                    };
                    let mut cursor = 0;
                    let _id = read_varint_from_slice(&handshake, &mut cursor);
                    let _protocol = read_varint_from_slice(&handshake, &mut cursor);
                    let _host = read_string_from_slice(&handshake, &mut cursor);
                    cursor += 2;
                    let next_state = read_varint_from_slice(&handshake, &mut cursor).unwrap_or(0);
                    let _second = read_frame(&mut stream, &mut raw);
                    record.lock().unwrap().push(Seen {
                        source,
                        next_state,
                        bytes_after_header: raw,
                    });
                    if next_state == 1 {
                        let json = r#"{"version":{"name":"1.21.4","protocol":769},"players":{"online":3,"max":20},"description":{"text":"Real server"}}"#;
                        let _ = stream.write_all(&status_packet(json));
                        let mut ping = Vec::new();
                        if let Some(body) = read_frame(&mut stream, &mut ping) {
                            let _ = stream.write_all(&with_packet_length(&body));
                        }
                    } else {
                        // Stands in for Login Success.
                        let _ = stream.write_all(&with_packet_length(&[0x02, b'o', b'k']));
                        let mut rest = [0_u8; 64];
                        while matches!(stream.read(&mut rest), Ok(count) if count > 0) {}
                    }
                });
            }
        });
        FakePaper { address, seen }
    }

    fn joins(&self) -> Vec<Seen> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|seen| seen.next_state == 2)
            .cloned()
            .collect()
    }
}

#[derive(Default)]
struct TestHooks {
    wakes: AtomicUsize,
    /// What a wake does: start the "server" on this relay after a delay.
    on_wake: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

impl RelayHooks for TestHooks {
    fn wake(&self) {
        self.wakes.fetch_add(1, Ordering::SeqCst);
        if let Some(on_wake) = self.on_wake.get() {
            on_wake();
        }
    }
}

fn relay(phase: RelayPhase, hold_timeout: Duration, hooks: Arc<TestHooks>) -> WakeRelay {
    relay_on("127.0.0.1", phase, hold_timeout, hooks)
}

fn relay_on(
    bind_host: &str,
    phase: RelayPhase,
    hold_timeout: Duration,
    hooks: Arc<TestHooks>,
) -> WakeRelay {
    WakeRelay::bind(
        bind_host,
        0,
        RelayOptions {
            phase,
            motd: "Nap time".to_string(),
            favicon: Some("data:image/png;base64,iVBORw0KGgo=".to_string()),
            estimate_secs: 40,
            hold_timeout,
        },
        hooks,
    )
    .unwrap()
}

fn address_of(relay: &WakeRelay) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), relay.port())
}

fn wait_for_phase(relay: &WakeRelay, phase: RelayPhase) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while relay.handle().phase() != phase {
        assert!(Instant::now() < deadline, "never reached {phase:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The bytes a 1.21 client sends to join: handshake + Login Start.
fn join_bytes(port: u16) -> Vec<u8> {
    let mut handshake = encode_varint(0x00);
    handshake.extend(encode_varint(767));
    handshake.extend(encode_varint(9));
    handshake.extend_from_slice(b"localhost");
    handshake.extend(port.to_be_bytes());
    handshake.extend(encode_varint(2));
    let mut login = encode_varint(0x00);
    login.extend(encode_varint(5));
    login.extend_from_slice(b"Steve");
    login.extend([0x42_u8; 16]);
    let mut bytes = with_packet_length(&handshake);
    bytes.extend(with_packet_length(&login));
    bytes
}

/// Joins and returns the first packet the server sent back, with the client's
/// own address.
fn join(address: SocketAddr) -> (Vec<u8>, SocketAddr) {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    stream.write_all(&join_bytes(address.port())).unwrap();
    let mut raw = Vec::new();
    let reply = read_frame(&mut stream, &mut raw).expect("a reply to the join");
    (reply, stream.local_addr().unwrap())
}

/// Pings like the server list and returns the status JSON.
fn ping(address: SocketAddr) -> serde_json::Value {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut handshake = encode_varint(0x00);
    handshake.extend(encode_varint(767));
    handshake.extend(encode_varint(9));
    handshake.extend_from_slice(b"localhost");
    handshake.extend(address.port().to_be_bytes());
    handshake.extend(encode_varint(1));
    let mut bytes = with_packet_length(&handshake);
    bytes.extend(with_packet_length(&[0x00]));
    stream.write_all(&bytes).unwrap();
    let mut raw = Vec::new();
    let body = read_frame(&mut stream, &mut raw).unwrap();
    let mut cursor = 1;
    let json = read_string_from_slice(&body, &mut cursor).unwrap();
    // The pong comes back too.
    let mut ping = vec![0x01];
    ping.extend(42_i64.to_be_bytes());
    stream.write_all(&with_packet_length(&ping)).unwrap();
    let pong = read_frame(&mut stream, &mut Vec::new()).unwrap();
    assert_eq!(pong, ping);
    serde_json::from_str(&json).unwrap()
}

#[test]
fn a_relayed_join_reaches_the_server_with_the_players_address() {
    let paper = FakePaper::start();
    let relay = relay(RelayPhase::Starting, HOLD_TIMEOUT, Arc::default());
    relay.handle().start_backend(paper.address, 30);
    wait_for_phase(&relay, RelayPhase::Online);

    let (reply, client) = join(address_of(&relay));
    assert_eq!(reply, [0x02, b'o', b'k']);
    let joins = paper.joins();
    assert_eq!(joins.len(), 1);
    // The PROXY header names the player, not the relay's own connection.
    assert_eq!(joins[0].source, Some(client));
    assert_eq!(joins[0].bytes_after_header, join_bytes(relay.port()));
    // mserve's readiness ping went in as LOCAL.
    assert!(
        paper
            .seen
            .lock()
            .unwrap()
            .iter()
            .any(|seen| seen.next_state == 1 && seen.source.is_none())
    );
}

#[test]
fn a_relay_on_every_interface_names_an_ipv4_player_by_its_ipv4_address() {
    let paper = FakePaper::start();
    let relay = relay_on(
        "0.0.0.0",
        RelayPhase::Starting,
        HOLD_TIMEOUT,
        Arc::default(),
    );
    relay.handle().start_backend(paper.address, 30);
    wait_for_phase(&relay, RelayPhase::Online);

    let (reply, client) = join(address_of(&relay));
    assert_eq!(reply, [0x02, b'o', b'k']);
    // The dual-stack socket sees ::ffff:127.0.0.1; the header says 127.0.0.1.
    assert_eq!(paper.joins()[0].source, Some(client));
    assert!(client.is_ipv4());
}

#[test]
fn a_join_while_asleep_wakes_the_server_and_gets_in_once_it_answers() {
    let hooks = Arc::new(TestHooks::default());
    let relay = relay(RelayPhase::Sleeping, HOLD_TIMEOUT, hooks.clone());
    let handle = relay.handle();
    let paper_address = Arc::new(Mutex::new(None));
    let started = paper_address.clone();
    let _ = hooks.on_wake.set(Box::new(move || {
        // The server boots a while after the join, like a real wake.
        let (handle, started) = (handle.clone(), started.clone());
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            let paper = FakePaper::start();
            handle.start_backend(paper.address, 30);
            *started.lock().unwrap() = Some(paper);
        });
    }));

    let began = Instant::now();
    let (reply, client) = join(address_of(&relay));
    assert!(began.elapsed() >= Duration::from_millis(1500));
    assert_eq!(reply, [0x02, b'o', b'k']);
    assert_eq!(hooks.wakes.load(Ordering::SeqCst), 1);
    let guard = paper_address.lock().unwrap();
    let joins = guard.as_ref().unwrap().joins();
    assert_eq!(joins.len(), 1);
    assert_eq!(joins[0].source, Some(client));
    // The held handshake and Login Start were replayed as sent.
    assert_eq!(joins[0].bytes_after_header, join_bytes(relay.port()));
}

#[test]
fn a_join_held_past_the_timeout_gets_the_wake_kick() {
    let hooks = Arc::new(TestHooks::default());
    let relay = relay(
        RelayPhase::Sleeping,
        Duration::from_millis(800),
        hooks.clone(),
    );
    let attempt = join_like_a_client(address_of(&relay), 2, true);
    let text = attempt.disconnect_text.expect("the kick");
    assert!(text.starts_with("§eWaking the server up…"), "{text}");
    assert!(attempt.closed_cleanly);
    assert_eq!(hooks.wakes.load(Ordering::SeqCst), 1);
    assert_eq!(relay.handle().phase(), RelayPhase::Starting);
}

#[test]
fn pings_get_the_sleeping_then_waking_status_then_the_real_server() {
    let hooks = Arc::new(TestHooks::default());
    let relay = relay(
        RelayPhase::Sleeping,
        Duration::from_millis(300),
        hooks.clone(),
    );
    let address = address_of(&relay);

    let asleep = ping(address);
    assert_eq!(asleep["description"]["text"], "Nap time");
    assert_eq!(asleep["favicon"], "data:image/png;base64,iVBORw0KGgo=");
    assert_eq!(asleep["version"]["protocol"], 767);
    // A ping never wakes the server.
    assert_eq!(hooks.wakes.load(Ordering::SeqCst), 0);

    // A join does; pings then read the estimate.
    let _ = join_like_a_client(address, 2, false);
    let waking = ping(address);
    let text = waking["description"]["text"].as_str().unwrap();
    assert!(
        text.contains("Waking up…") && text.contains("about 40 s"),
        "{text}"
    );
    assert!(!text.contains('\u{2014}'));

    let paper = FakePaper::start();
    relay.handle().start_backend(paper.address, 30);
    wait_for_phase(&relay, RelayPhase::Online);
    let online = ping(address);
    assert_eq!(online["description"]["text"], "Real server");
    assert_eq!(online["players"]["online"], 3);

    // Back to sleep: the sleeping status again.
    relay.handle().set_sleeping("Zzz".to_string(), None);
    let again = ping(address);
    assert_eq!(again["description"]["text"], "Zzz");
    assert!(again.get("favicon").is_none());
}

#[test]
fn shutting_the_relay_down_frees_the_port_and_kicks_a_held_join() {
    let relay = relay(RelayPhase::Starting, HOLD_TIMEOUT, Arc::default());
    let address = address_of(&relay);
    let held = std::thread::spawn(move || join_like_a_client(address, 2, true));
    std::thread::sleep(Duration::from_millis(300));

    relay.shutdown_and_wait(Duration::from_secs(5));
    let attempt = held.join().unwrap();
    assert!(attempt.disconnect_text.is_some());
    assert!(std::net::TcpListener::bind(address).is_ok());
}

#[test]
fn a_dropped_relay_lets_go_of_the_port_too() {
    let relay = relay(RelayPhase::Sleeping, HOLD_TIMEOUT, Arc::default());
    let address = address_of(&relay);
    drop(relay);
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::net::TcpListener::bind(address).is_err() {
        assert!(Instant::now() < deadline, "the port stayed held");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn mserves_own_status_ping_reaches_a_server_that_takes_proxy_protocol() {
    let paper = FakePaper::start();
    let status = collect_status_ping_via(
        "127.0.0.1",
        paper.address.port(),
        Duration::from_secs(2),
        true,
    );
    assert_eq!(status.players_online, Some(3));
    assert_eq!(status.server_version.as_deref(), Some("1.21.4"));
    // Without the header the server drops the ping.
    let plain = collect_status_ping_via(
        "127.0.0.1",
        paper.address.port(),
        Duration::from_millis(500),
        false,
    );
    assert_eq!(plain.players_online, None);
}

#[test]
fn the_waking_estimate_counts_down_in_steps_of_five() {
    let relay = relay(RelayPhase::Sleeping, HOLD_TIMEOUT, Arc::default());
    let inner = &relay.handle.inner;
    assert!(inner.begin_wake());
    assert!(!inner.begin_wake());
    assert_eq!(inner.remaining_secs(), 40);
    inner.state().starting_since = Instant::now() - Duration::from_secs(12);
    assert_eq!(inner.remaining_secs(), 30);
    inner.state().starting_since = Instant::now() - Duration::from_secs(90);
    assert_eq!(inner.remaining_secs(), 5);
}
