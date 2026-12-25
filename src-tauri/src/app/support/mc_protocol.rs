//! Minimal Minecraft Java-edition protocol codec shared by the Server-List-Ping
//! telemetry probe, the sleep-mode wake listener and the seamless-wake relay.
//! Only the handful of packets those need are implemented: VarInt/String
//! framing, the client handshake, the status response, a login disconnect, and
//! the PROXY protocol v2 header the relay puts in front of a connection.
//!
//! std-only (no async, no external crates) so it compiles identically on Windows
//! and Linux.

use std::io::Read;
use std::net::{IpAddr, SocketAddr};

/// Encodes a Minecraft protocol VarInt.
pub(in crate::app) fn encode_varint(value: i32) -> Vec<u8> {
    let mut encoded = Vec::new();
    let mut unsigned = value as u32;

    loop {
        let mut temp = (unsigned & 0b0111_1111) as u8;
        unsigned >>= 7;

        if unsigned != 0 {
            temp |= 0b1000_0000;
        }

        encoded.push(temp);

        if unsigned == 0 {
            break;
        }
    }

    encoded
}

/// Decodes a VarInt by pulling one byte at a time from `next_byte`, so the same
/// logic serves both a live TCP stream and an in-memory packet slice.
fn read_varint(mut next_byte: impl FnMut() -> Result<u8, String>) -> Result<i32, String> {
    let mut result = 0_i32;
    let mut bytes_read = 0;

    loop {
        if bytes_read >= 5 {
            return Err("VarInt is too big.".to_string());
        }

        let value = i32::from(next_byte()?);
        result |= (value & 0x7F) << (7 * bytes_read);
        bytes_read += 1;

        if (value & 0x80) == 0 {
            break;
        }
    }

    Ok(result)
}

pub(in crate::app) fn read_varint_from_stream(stream: &mut impl Read) -> Result<i32, String> {
    read_varint(|| {
        let mut byte = [0_u8; 1];
        stream
            .read_exact(&mut byte)
            .map_err(|err| err.to_string())?;
        Ok(byte[0])
    })
}

pub(in crate::app) fn read_varint_from_slice(
    data: &[u8],
    cursor: &mut usize,
) -> Result<i32, String> {
    read_varint(|| {
        let byte = *data
            .get(*cursor)
            .ok_or_else(|| "Unexpected end of packet while reading VarInt.".to_string())?;
        *cursor += 1;
        Ok(byte)
    })
}

pub(in crate::app) fn read_string_from_slice(
    data: &[u8],
    cursor: &mut usize,
) -> Result<String, String> {
    let length = read_varint_from_slice(data, cursor)?;
    if length < 0 {
        return Err("String length was negative.".to_string());
    }

    let length = usize::try_from(length).map_err(|_| "Invalid string length.".to_string())?;
    let end = cursor.saturating_add(length);
    let bytes = data
        .get(*cursor..end)
        .ok_or_else(|| "Unexpected end of packet while reading string.".to_string())?;
    *cursor = end;

    String::from_utf8(bytes.to_vec()).map_err(|err| err.to_string())
}

/// Prefixes a packet payload with its VarInt length (the Minecraft framing).
pub(in crate::app) fn with_packet_length(payload: &[u8]) -> Vec<u8> {
    let mut packet = encode_varint(payload.len() as i32);
    packet.extend_from_slice(payload);
    packet
}

/// Encodes a Minecraft protocol String (VarInt length prefix + UTF-8 bytes).
fn encode_string(value: &str) -> Vec<u8> {
    let bytes = value.as_bytes();
    let mut encoded = encode_varint(bytes.len() as i32);
    encoded.extend_from_slice(bytes);
    encoded
}

/// The client's opening handshake: which protocol version it speaks and what it
/// wants next (1 = status/ping, 2 = login, 3 = transfer).
pub(in crate::app) struct Handshake {
    pub protocol_version: i32,
    pub next_state: i32,
}

/// Largest handshake frame accepted (the address is at most 255 characters).
pub(in crate::app) const MAX_HANDSHAKE_LENGTH: usize = 1024;

/// Reads one length-prefixed handshake packet from a freshly-accepted client.
/// Layout: [len][packetId=0x00][protocolVersion VarInt][serverAddress String]
/// [serverPort u16][nextState VarInt].
pub(in crate::app) fn read_handshake(stream: &mut impl Read) -> Result<Handshake, String> {
    let packet_length = read_varint_from_stream(stream)?;
    let packet_length =
        usize::try_from(packet_length).map_err(|_| "Invalid handshake length.".to_string())?;
    // Guard against a hostile/oversized frame.
    if packet_length == 0 || packet_length > MAX_HANDSHAKE_LENGTH {
        return Err("Unexpected handshake packet size.".to_string());
    }

    let mut packet = vec![0_u8; packet_length];
    stream
        .read_exact(&mut packet)
        .map_err(|err| err.to_string())?;
    parse_handshake(&packet)
}

/// Parses the body of a handshake packet (the frame without its length prefix).
pub(in crate::app) fn parse_handshake(packet: &[u8]) -> Result<Handshake, String> {
    let mut cursor = 0_usize;
    let packet_id = read_varint_from_slice(packet, &mut cursor)?;
    if packet_id != 0x00 {
        return Err(format!("Unexpected handshake packet id: {packet_id}."));
    }

    let protocol_version = read_varint_from_slice(packet, &mut cursor)?;
    let _server_address = read_string_from_slice(packet, &mut cursor)?;
    // Server port: two big-endian bytes we don't need but must skip.
    cursor = cursor.saturating_add(2);
    let next_state = read_varint_from_slice(packet, &mut cursor)?;

    Ok(Handshake {
        protocol_version,
        next_state,
    })
}

/// Builds the JSON status-response body for a sleeping server. The client's own
/// protocol is echoed back so the entry renders as joinable (no "outdated
/// client" warning) — that's what makes the client actually attempt a login,
/// which is our wake trigger.
///
/// The client reads the MOTD as one legacy string, so `§r` goes before each line
/// break: the editor's preview starts every line unformatted.
///
/// `favicon` is the `data:image/png;base64,…` icon the server list shows; without
/// one the field is left out and the client shows its default icon.
pub(in crate::app) fn build_status_response_json(
    motd: &str,
    protocol_version: i32,
    favicon: Option<&str>,
) -> String {
    build_named_status_response_json("Sleeping", motd, protocol_version, favicon)
}

/// [`build_status_response_json`] with another version name, for a server
/// that is waking up rather than asleep.
pub(in crate::app) fn build_named_status_response_json(
    version_name: &str,
    motd: &str,
    protocol_version: i32,
    favicon: Option<&str>,
) -> String {
    let mut response = serde_json::json!({
        "version": { "name": version_name, "protocol": protocol_version },
        "players": { "online": 0, "max": 0, "sample": [] },
        "description": { "text": motd.replace('\n', "§r\n") },
    });
    if let Some(favicon) = favicon {
        response["favicon"] = serde_json::Value::from(favicon);
    }
    response.to_string()
}

/// Wraps a status-response JSON string in a status packet (state 1, id 0x00).
pub(in crate::app) fn build_status_packet(json: &str) -> Vec<u8> {
    let mut payload = encode_varint(0x00);
    payload.extend_from_slice(&encode_string(json));
    with_packet_length(&payload)
}

/// Builds a login Disconnect packet (login state, id 0x00) carrying a chat JSON
/// message — used to tell a joining player the server is waking up.
pub(in crate::app) fn build_login_disconnect_packet(message: &str) -> Vec<u8> {
    let reason = serde_json::json!({ "text": message }).to_string();
    let mut payload = encode_varint(0x00);
    payload.extend_from_slice(&encode_string(&reason));
    with_packet_length(&payload)
}

/// The PROXY protocol v2 signature every header starts with.
const PROXY_V2_SIGNATURE: [u8; 12] = [
    0x0D, 0x0A, 0x0D, 0x0A, 0x00, 0x0D, 0x0A, 0x51, 0x55, 0x49, 0x54, 0x0A,
];

/// A PROXY protocol v2 header for a TCP connection that `source` (the player)
/// opened to `destination` (the address it reached). A server with
/// `proxy-protocol` on takes the player's address from it, so bans by IP and
/// the logs see the player rather than the relay. An IPv4-mapped address (from a
/// dual-stack socket) is sent as the IPv4 address it is, so a ban by IP matches.
/// A mixed pair is sent as IPv6, with the IPv4 side mapped.
pub(in crate::app) fn proxy_v2_header(source: SocketAddr, destination: SocketAddr) -> Vec<u8> {
    let mut header = PROXY_V2_SIGNATURE.to_vec();
    header.push(0x21); // version 2, PROXY command
    match (source.ip().to_canonical(), destination.ip().to_canonical()) {
        (IpAddr::V4(from), IpAddr::V4(to)) => {
            header.push(0x11); // TCP over IPv4
            header.extend_from_slice(&12_u16.to_be_bytes());
            header.extend_from_slice(&from.octets());
            header.extend_from_slice(&to.octets());
        }
        (from, to) => {
            let v6 = |ip: IpAddr| match ip {
                IpAddr::V4(v4) => v4.to_ipv6_mapped(),
                IpAddr::V6(v6) => v6,
            };
            header.push(0x21); // TCP over IPv6
            header.extend_from_slice(&36_u16.to_be_bytes());
            header.extend_from_slice(&v6(from).octets());
            header.extend_from_slice(&v6(to).octets());
        }
    }
    header.extend_from_slice(&source.port().to_be_bytes());
    header.extend_from_slice(&destination.port().to_be_bytes());
    header
}

/// A PROXY protocol v2 header with the LOCAL command: a connection the proxy
/// opened itself (mserve's own status pings). Paper accepts it and keeps the
/// socket's own address; without any header it drops the connection.
pub(in crate::app) fn proxy_v2_local_header() -> Vec<u8> {
    let mut header = PROXY_V2_SIGNATURE.to_vec();
    header.extend_from_slice(&[0x20, 0x00, 0x00, 0x00]); // v2 LOCAL, UNSPEC, no addresses
    header
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpStream;

    #[test]
    fn a_mapped_ipv4_player_is_sent_as_ipv4() {
        let mapped = |ip: [u8; 4], port| {
            SocketAddr::new(
                IpAddr::V6(std::net::Ipv4Addr::from(ip).to_ipv6_mapped()),
                port,
            )
        };
        let header = proxy_v2_header(
            mapped([203, 0, 113, 7], 51000),
            mapped([10, 0, 0, 2], 25565),
        );
        assert_eq!(header[13], 0x11);
        assert_eq!(&header[16..20], &[203, 0, 113, 7]);
    }

    #[test]
    fn encode_varint_matches_known_values() {
        assert_eq!(encode_varint(0), vec![0x00]);
        assert_eq!(encode_varint(1), vec![0x01]);
        assert_eq!(encode_varint(127), vec![0x7f]);
        assert_eq!(encode_varint(128), vec![0x80, 0x01]);
        assert_eq!(encode_varint(255), vec![0xff, 0x01]);
        assert_eq!(encode_varint(25565), vec![0xdd, 0xc7, 0x01]);
    }

    #[test]
    fn varint_round_trips_through_slice() {
        for value in [0, 1, 127, 128, 255, 25565, 2_097_151, i32::MAX] {
            let encoded = encode_varint(value);
            let mut cursor = 0;
            assert_eq!(
                read_varint_from_slice(&encoded, &mut cursor).unwrap(),
                value
            );
            assert_eq!(cursor, encoded.len());
        }
    }

    #[test]
    fn string_round_trips_through_slice() {
        let mut data = encode_string("hi there");
        let extra = data.len();
        data.push(0xAB); // trailing byte should be left untouched
        let mut cursor = 0;
        assert_eq!(
            read_string_from_slice(&data, &mut cursor).unwrap(),
            "hi there"
        );
        assert_eq!(cursor, extra);
    }

    #[test]
    fn read_handshake_parses_status_intent() {
        // Build a real handshake packet and feed it through a loopback socket.
        let mut payload = encode_varint(0x00); // packet id
        payload.extend_from_slice(&encode_varint(765)); // protocol version
        payload.extend_from_slice(&encode_string("localhost")); // server address
        payload.extend_from_slice(&[0x63, 0xDD]); // port 25565, big-endian
        payload.extend_from_slice(&encode_varint(1)); // next state: status
        let framed = with_packet_length(&payload);

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            std::io::Write::write_all(&mut client, &framed).unwrap();
        });

        let mut stream = TcpStream::connect(addr).unwrap();
        let handshake = read_handshake(&mut stream).unwrap();
        assert_eq!(handshake.protocol_version, 765);
        assert_eq!(handshake.next_state, 1);
        handle.join().unwrap();
    }

    #[test]
    fn status_response_json_carries_motd_and_protocol() {
        let json = build_status_response_json("Sleeping. Join to wake", 765, None);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["description"]["text"], "Sleeping. Join to wake");
        assert_eq!(parsed["version"]["protocol"], 765);
        assert_eq!(parsed["players"]["online"], 0);
        assert!(parsed.get("favicon").is_none());
    }

    #[test]
    fn status_response_carries_the_favicon_when_there_is_one() {
        let favicon = "data:image/png;base64,iVBORw0KGgo=";
        let json = build_status_response_json("nap", 765, Some(favicon));
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["favicon"], favicon);
    }

    /// BUG-035: the client reads the MOTD as one legacy string, so line 1's
    /// formatting would carry into line 2, unlike in the editor's preview.
    #[test]
    fn status_response_resets_motd_formatting_at_the_line_break() {
        let json = build_status_response_json("§a§lHello\nWorld", 765, None);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["description"]["text"], "§a§lHello§r\nWorld");
    }

    #[test]
    fn status_packet_framing_round_trips() {
        let json = build_status_response_json("nap", 765, None);
        let packet = build_status_packet(&json);
        // [len][id=0x00][string]
        let mut cursor = 0;
        let declared_len = read_varint_from_slice(&packet, &mut cursor).unwrap() as usize;
        assert_eq!(declared_len, packet.len() - cursor);
        let id = read_varint_from_slice(&packet, &mut cursor).unwrap();
        assert_eq!(id, 0x00);
        let body = read_string_from_slice(&packet, &mut cursor).unwrap();
        assert_eq!(body, json);
    }

    #[test]
    fn login_disconnect_carries_chat_message() {
        let packet = build_login_disconnect_packet("Waking up, rejoin soon");
        let mut cursor = 0;
        let _len = read_varint_from_slice(&packet, &mut cursor).unwrap();
        let id = read_varint_from_slice(&packet, &mut cursor).unwrap();
        assert_eq!(id, 0x00);
        let body = read_string_from_slice(&packet, &mut cursor).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(parsed["text"], "Waking up, rejoin soon");
    }

    #[test]
    fn a_handshake_body_parses_without_a_socket() {
        let mut payload = encode_varint(0x00);
        payload.extend_from_slice(&encode_varint(767));
        payload.extend_from_slice(&encode_string("play.example.net"));
        payload.extend_from_slice(&25565_u16.to_be_bytes());
        payload.extend_from_slice(&encode_varint(2));
        let handshake = parse_handshake(&payload).unwrap();
        assert_eq!(handshake.protocol_version, 767);
        assert_eq!(handshake.next_state, 2);

        payload[0] = 0x01;
        assert!(parse_handshake(&payload).is_err());
    }

    #[test]
    fn a_proxy_v2_header_carries_both_ipv4_addresses() {
        let source: SocketAddr = "203.0.113.7:50123".parse().unwrap();
        let destination: SocketAddr = "192.168.1.10:25565".parse().unwrap();
        let header = proxy_v2_header(source, destination);
        assert_eq!(&header[..12], &PROXY_V2_SIGNATURE);
        assert_eq!(header[12], 0x21);
        assert_eq!(header[13], 0x11);
        assert_eq!(u16::from_be_bytes([header[14], header[15]]), 12);
        assert_eq!(&header[16..20], &[203, 0, 113, 7]);
        assert_eq!(&header[20..24], &[192, 168, 1, 10]);
        assert_eq!(u16::from_be_bytes([header[24], header[25]]), 50123);
        assert_eq!(u16::from_be_bytes([header[26], header[27]]), 25565);
        assert_eq!(header.len(), 28);
    }

    #[test]
    fn a_mixed_family_proxy_v2_header_is_sent_as_ipv6() {
        let source: SocketAddr = "[2001:db8::1]:40000".parse().unwrap();
        let destination: SocketAddr = "10.0.0.2:25565".parse().unwrap();
        let header = proxy_v2_header(source, destination);
        assert_eq!(header[13], 0x21);
        assert_eq!(u16::from_be_bytes([header[14], header[15]]), 36);
        assert_eq!(header.len(), 16 + 36);
        // The IPv4 side is mapped (::ffff:10.0.0.2).
        assert_eq!(&header[32 + 10..32 + 16], &[0xFF, 0xFF, 10, 0, 0, 2]);
    }

    #[test]
    fn a_local_proxy_v2_header_has_no_addresses() {
        let header = proxy_v2_local_header();
        assert_eq!(&header[..12], &PROXY_V2_SIGNATURE);
        assert_eq!(&header[12..], &[0x20, 0x00, 0x00, 0x00]);
    }
}
