//! Server List Ping: whether the port answers, players, version and MOTD.

use crate::app::support::mc_protocol::{
    encode_varint, proxy_v2_local_header, read_string_from_slice, read_varint_from_slice,
    read_varint_from_stream, with_packet_length,
};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

#[derive(Default)]
pub(in crate::app) struct StatusPingResult {
    pub players_online: Option<u32>,
    pub players_max: Option<u32>,
    pub server_version: Option<String>,
}

/// Cheap "is the port accepting TCP connections" probe. This is the universal
/// signal that a server has finished loading and bound its port — it replaces
/// scraping the console for a provider-specific "Done (..)!" line.
pub(in crate::app) fn probe_port(host: &str, port: u16, timeout: Duration) -> bool {
    let Ok(mut addresses) = format!("{host}:{port}").to_socket_addrs() else {
        return false;
    };
    let Some(address) = addresses.next() else {
        return false;
    };
    TcpStream::connect_timeout(&address, timeout).is_ok()
}

/// Largest packet the protocol allows (a 3-byte VarInt length). Anything above
/// this is garbage or hostile, and must not drive an allocation.
const MAX_PACKET_LENGTH: i32 = 2_097_151;

/// Validates a status-response length prefix before it sizes a buffer.
fn status_packet_length(declared: i32) -> Result<usize, String> {
    if declared <= 0 {
        return Err("Status packet was empty.".to_string());
    }
    if declared > MAX_PACKET_LENGTH {
        return Err("Status packet is too large.".to_string());
    }
    usize::try_from(declared).map_err(|_| "Invalid packet length.".to_string())
}

/// A Server List Ping of `host:port`. With `proxy_protocol` (a server behind
/// mserve's wake relay) the ping opens with a PROXY v2 LOCAL header, which a
/// Paper server with `proxy-protocol` on needs on every connection.
pub(in crate::app) fn collect_status_ping_via(
    host: &str,
    port: u16,
    timeout: Duration,
    proxy_protocol: bool,
) -> StatusPingResult {
    let query = || -> Result<StatusPingResult, String> {
        let address = format!("{host}:{port}");
        let socket_address = address
            .to_socket_addrs()
            .map_err(|err| err.to_string())?
            .next()
            .ok_or_else(|| "Could not resolve telemetry host.".to_string())?;

        let mut stream =
            TcpStream::connect_timeout(&socket_address, timeout).map_err(|err| err.to_string())?;
        stream
            .set_read_timeout(Some(timeout))
            .map_err(|err| err.to_string())?;
        stream
            .set_write_timeout(Some(timeout))
            .map_err(|err| err.to_string())?;

        if proxy_protocol {
            stream
                .write_all(&proxy_v2_local_header())
                .map_err(|err| err.to_string())?;
        }

        let host_bytes = host.as_bytes();

        let mut handshake_payload = vec![0x00];
        handshake_payload.extend_from_slice(&encode_varint(754));
        handshake_payload.extend_from_slice(&encode_varint(host_bytes.len() as i32));
        handshake_payload.extend_from_slice(host_bytes);
        handshake_payload.extend_from_slice(&port.to_be_bytes());
        handshake_payload.extend_from_slice(&encode_varint(1));

        stream
            .write_all(&with_packet_length(&handshake_payload))
            .map_err(|err| err.to_string())?;

        let status_request_payload = [0x00_u8];
        stream
            .write_all(&with_packet_length(&status_request_payload))
            .map_err(|err| err.to_string())?;

        let packet_length = status_packet_length(read_varint_from_stream(&mut stream)?)?;
        let mut packet = vec![0_u8; packet_length];
        stream
            .read_exact(&mut packet)
            .map_err(|err| err.to_string())?;

        let mut cursor = 0_usize;
        let packet_id = read_varint_from_slice(&packet, &mut cursor)?;
        if packet_id != 0 {
            return Err("Unexpected packet id from status query.".to_string());
        }

        let response_json = read_string_from_slice(&packet, &mut cursor)?;
        let parsed: Value = serde_json::from_str(&response_json).map_err(|err| err.to_string())?;

        let players_online = parsed
            .pointer("/players/online")
            .and_then(serde_json::Value::as_u64)
            .and_then(|value| u32::try_from(value).ok());
        let players_max = parsed
            .pointer("/players/max")
            .and_then(serde_json::Value::as_u64)
            .and_then(|value| u32::try_from(value).ok());
        let server_version = parsed
            .pointer("/version/name")
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(std::string::ToString::to_string);

        Ok(StatusPingResult {
            players_online,
            players_max,
            server_version,
        })
    };

    query().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_packet_length_is_bounded() {
        // Regression: any positive VarInt (up to i32::MAX) used to size
        // the read buffer, i.e. a ~2 GiB allocation from a hostile responder.
        assert_eq!(status_packet_length(120), Ok(120));
        assert_eq!(status_packet_length(MAX_PACKET_LENGTH), Ok(2_097_151));
        assert!(status_packet_length(MAX_PACKET_LENGTH + 1).is_err());
        assert!(status_packet_length(i32::MAX).is_err());
        assert!(status_packet_length(0).is_err());
        assert!(status_packet_length(-5).is_err());
    }
}
