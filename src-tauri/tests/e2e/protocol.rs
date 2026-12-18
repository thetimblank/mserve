//! The little of Server List Ping and RCON the checks need.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

fn encode_varint(mut value: u32) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let mut byte = (value & 0x7F) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            break;
        }
    }
    out
}

fn read_varint(stream: &mut TcpStream) -> Option<i32> {
    let (mut result, mut shift) = (0i32, 0);
    loop {
        if shift >= 35 {
            return None;
        }
        let mut b = [0u8; 1];
        stream.read_exact(&mut b).ok()?;
        result |= ((b[0] & 0x7F) as i32) << shift;
        if b[0] & 0x80 == 0 {
            return Some(result);
        }
        shift += 7;
    }
}

/// Returns the version string reported by Server List Ping, if any.
pub(super) fn slp_version(port: u16) -> Option<String> {
    let mut stream = TcpStream::connect_timeout(
        &format!("127.0.0.1:{port}").parse().unwrap(),
        Duration::from_secs(2),
    )
    .ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(3))).ok()?;

    let host = "127.0.0.1";
    let mut handshake = vec![0x00];
    handshake.extend_from_slice(&encode_varint(754));
    handshake.extend_from_slice(&encode_varint(host.len() as u32));
    handshake.extend_from_slice(host.as_bytes());
    handshake.extend_from_slice(&port.to_be_bytes());
    handshake.extend_from_slice(&encode_varint(1));
    let mut packet = encode_varint(handshake.len() as u32);
    packet.extend_from_slice(&handshake);
    stream.write_all(&packet).ok()?;

    let mut request = encode_varint(1);
    request.push(0x00);
    stream.write_all(&request).ok()?;

    let _len = read_varint(&mut stream)?;
    let _packet_id = read_varint(&mut stream)?;
    let json_len = read_varint(&mut stream)? as usize;
    let mut json = vec![0u8; json_len];
    stream.read_exact(&mut json).ok()?;
    let parsed: serde_json::Value = serde_json::from_slice(&json).ok()?;
    parsed["version"]["name"].as_str().map(|s| s.to_string())
}

/// Runs one RCON command and returns the response body.
pub(super) fn rcon_command(port: u16, password: &str, command: &str) -> Option<String> {
    let mut stream = TcpStream::connect_timeout(
        &format!("127.0.0.1:{port}").parse().unwrap(),
        Duration::from_secs(2),
    )
    .ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(3))).ok()?;

    let send = |stream: &mut TcpStream, id: i32, kind: i32, body: &str| -> Option<()> {
        let body_bytes = body.as_bytes();
        let length = (4 + 4 + body_bytes.len() + 2) as i32;
        let mut packet = Vec::new();
        packet.extend_from_slice(&length.to_le_bytes());
        packet.extend_from_slice(&id.to_le_bytes());
        packet.extend_from_slice(&kind.to_le_bytes());
        packet.extend_from_slice(body_bytes);
        packet.push(0);
        packet.push(0);
        stream.write_all(&packet).ok()
    };
    let recv = |stream: &mut TcpStream| -> Option<(i32, String)> {
        let mut len_buf = [0u8; 4];
        stream.read_exact(&mut len_buf).ok()?;
        let len = i32::from_le_bytes(len_buf) as usize;
        let mut buf = vec![0u8; len];
        stream.read_exact(&mut buf).ok()?;
        let id = i32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        let body = String::from_utf8_lossy(&buf[8..buf.len().saturating_sub(2)]).to_string();
        Some((id, body))
    };

    send(&mut stream, 1, 3, password)?; // auth
    let (auth_id, _) = recv(&mut stream)?;
    if auth_id == -1 {
        return None; // rejected
    }
    send(&mut stream, 2, 2, command)?; // exec
    let (_, body) = recv(&mut stream)?;
    Some(body)
}
