use super::super::{RconConfig, RuntimeServerConfig, TpsCommandState};
use super::mserve_config::{default_telemetry_host, default_telemetry_port};
use super::proxy_config::ProxyKind;
use super::rcon::RconClient;
use super::server_properties::read_property;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::num::NonZeroUsize;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Default)]
pub(in crate::app) struct StatusPingResult {
    pub players_online: Option<u32>,
    pub players_max: Option<u32>,
    pub server_version: Option<String>,
}

#[derive(Default, Clone)]
pub(in crate::app) struct ProcessMetricsResult {
    pub ram_bytes: Option<u64>,
    pub ram_used: Option<f64>,
    pub cpu_used: Option<f64>,
}

// ---------------------------------------------------------------------------
// Server List Ping (the unauthenticated status protocol every Java server and
// proxy answers). Universal source for online/players/version. The low-level
// VarInt/String codec lives in `mc_protocol` (shared with the sleep listener).
// ---------------------------------------------------------------------------

use super::mc_protocol::{
    encode_varint, read_string_from_slice, read_varint_from_slice, read_varint_from_stream,
    with_packet_length,
};

fn clamp_percentage(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }

    value.clamp(0.0, 100.0)
}

fn ram_percent_from_bytes(memory_bytes: u64, configured_ram_gb: Option<f64>) -> Option<f64> {
    let limit_gb = configured_ram_gb.filter(|value| value.is_finite() && *value > 0.0)?;
    let limit_bytes = limit_gb * (1024.0 * 1024.0 * 1024.0);
    if limit_bytes <= 0.0 {
        return None;
    }

    let percentage = (memory_bytes as f64 / limit_bytes) * 100.0;
    Some(clamp_percentage(percentage))
}

/// The specific address a server is pinned to via `server-ip` (for a proxy, via
/// its own config file), if any. A wildcard (or empty) value means "all
/// interfaces", which loopback reaches.
fn pinned_address(directory: &std::path::Path, provider_name: &str) -> Option<String> {
    let address = match ProxyKind::from_provider_name(provider_name) {
        Some(proxy) => proxy.read_bind(directory).map(|bind| bind.host),
        None => read_property(directory, "server-ip"),
    };
    address.filter(|value| !matches!(value.as_str(), "0.0.0.0" | "::" | "[::]"))
}

pub(in crate::app) fn resolve_telemetry_target(
    config: &RuntimeServerConfig,
    directory: &std::path::Path,
) -> (String, u16) {
    let configured_host = config
        .telemetry_host
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let host = match configured_host {
        // A deliberately customized telemetry host always wins.
        Some(host) if host != default_telemetry_host() => host.to_string(),
        // The default loopback target can't reach a server pinned to a specific
        // address (it only listens there), so follow the pin — otherwise the
        // readiness probe never succeeds and the server sits in `starting`.
        _ => {
            pinned_address(directory, config.provider_name()).unwrap_or_else(default_telemetry_host)
        }
    };

    let port = config
        .telemetry_port
        .filter(|value| *value > 0)
        .unwrap_or_else(|| default_telemetry_port(directory, config.provider_name()));

    (host, port)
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

pub(in crate::app) fn collect_status_ping(
    host: &str,
    port: u16,
    timeout: Duration,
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

pub(in crate::app) fn infer_provider_version(config: &RuntimeServerConfig) -> Option<String> {
    config.provider.as_ref().and_then(|provider| {
        let version = provider.provider_version.trim();
        if version.is_empty() {
            None
        } else {
            Some(version.to_string())
        }
    })
}

// ---------------------------------------------------------------------------
// Process metrics via sysinfo (cross-platform, no shell-out). One process-wide
// `System` is shared by every supervisor: the process table is only held once
// (instead of once per running server) and CPU% stays accurate because the
// same instance persists across refreshes. Refreshes are rate-limited so
// several supervisors polling near-simultaneously reuse one snapshot instead
// of producing bogus near-zero CPU deltas.
// ---------------------------------------------------------------------------

/// Minimum spacing between full process-table refreshes.
const PROCESS_REFRESH_MIN_INTERVAL: Duration = Duration::from_millis(1000);

struct SharedSystem {
    system: System,
    last_refresh: Option<std::time::Instant>,
}

static SHARED_SYSTEM: Mutex<Option<SharedSystem>> = Mutex::new(None);

/// Converts a summed per-core CPU figure (sysinfo reports 100% per fully busy
/// core) into a share of the whole machine, 0–100.
fn machine_cpu_percent(per_core_total: f64, logical_cpus: usize) -> f64 {
    clamp_percentage(per_core_total / logical_cpus.max(1) as f64)
}

fn logical_cpu_count() -> usize {
    static COUNT: OnceLock<usize> = OnceLock::new();
    *COUNT.get_or_init(|| std::thread::available_parallelism().map_or(1, NonZeroUsize::get))
}

/// Walks parent links to decide whether `pid` is `root` or a descendant of it.
/// Capped so a malformed/cyclic parent chain can never loop forever.
fn is_in_subtree(system: &System, pid: Pid, root: Pid) -> bool {
    if pid == root {
        return true;
    }
    let mut current = pid;
    for _ in 0..64 {
        let Some(process) = system.process(current) else {
            return false;
        };
        let Some(parent) = process.parent() else {
            return false;
        };
        if parent == root {
            return true;
        }
        current = parent;
    }
    false
}

pub(in crate::app) fn collect_process_metrics(
    pid: u32,
    configured_ram_gb: Option<f64>,
) -> ProcessMetricsResult {
    let Ok(mut guard) = SHARED_SYSTEM.lock() else {
        return ProcessMetricsResult::default();
    };
    let shared = guard.get_or_insert_with(|| SharedSystem {
        system: System::new(),
        last_refresh: None,
    });

    let root = Pid::from_u32(pid);
    // Refresh every process (not just `root`) so we can sum the whole subtree.
    // Some server jars (modern bundlers/launchers) run as a small bootstrap that
    // spawns the real JVM as a child, so the heap-holding process is often a
    // descendant of the PID we spawned, not the PID itself. Summing the subtree
    // gives the true memory/CPU regardless of how the server chose to launch.
    let due = shared
        .last_refresh
        .is_none_or(|at| at.elapsed() >= PROCESS_REFRESH_MIN_INTERVAL);
    if due {
        shared.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory(),
        );
        shared.last_refresh = Some(std::time::Instant::now());
    }
    let system = &shared.system;

    if system.process(root).is_none() {
        return ProcessMetricsResult::default();
    }

    let pids: Vec<Pid> = system.processes().keys().copied().collect();
    let mut ram_bytes: u64 = 0;
    let mut cpu_total: f64 = 0.0;
    for pid in pids {
        if !is_in_subtree(system, pid, root) {
            continue;
        }
        if let Some(process) = system.process(pid) {
            ram_bytes = ram_bytes.saturating_add(process.memory());
            cpu_total += f64::from(process.cpu_usage());
        }
    }

    let cpu_used = Some(machine_cpu_percent(cpu_total, logical_cpu_count()));
    let ram_used = ram_percent_from_bytes(ram_bytes, configured_ram_gb);

    ProcessMetricsResult {
        ram_bytes: Some(ram_bytes),
        ram_used,
        cpu_used,
    }
}

// ---------------------------------------------------------------------------
// TPS via RCON. There is no external protocol that exposes TPS, so we ask the
// server itself through a real request/response channel. The exact command
// differs by server software, so we detect which one works once and cache it.
// ---------------------------------------------------------------------------

fn strip_minecraft_formatting(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{00a7}' {
            // Section sign: drop it and the following format code.
            chars.next();
            continue;
        }
        if ch == '\u{001b}' {
            // ANSI escape: skip until the terminating 'm'.
            for next in chars.by_ref() {
                if next == 'm' {
                    break;
                }
            }
            continue;
        }
        output.push(ch);
    }
    output
}

/// First decimal number appearing in `text` (e.g. "  20.0, 19.9" -> 20.0).
fn first_float_in(text: &str) -> Option<f64> {
    let mut number = String::new();
    let mut started = false;
    for ch in text.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            number.push(ch);
            started = true;
        } else if started {
            break;
        }
    }
    number.parse::<f64>().ok()
}

fn first_float_after(text: &str, needle: &str) -> Option<f64> {
    let lower = text.to_lowercase();
    let position = lower.find(&needle.to_lowercase())? + needle.len();
    first_float_in(text.get(position..)?)
}

/// Parses Paper/Spigot/Purpur/Folia `tps` output, e.g.
/// "TPS from last 1m, 5m, 15m: 20.0, 20.0, 19.9". Returns the first (shortest
/// window) value. The numbers come *after* the colon — we must not read the
/// interval labels ("1m", "5m") which precede it, or every server reads as 1 TPS.
fn parse_paper_tps(response: &str) -> Option<f64> {
    let cleaned = strip_minecraft_formatting(response);
    let lower = cleaned.to_lowercase();
    let from_last = lower.find("from last")?;
    let colon_rel = cleaned.get(from_last..)?.find(':')?;
    let after = cleaned.get(from_last + colon_rel + 1..)?;
    let value = first_float_in(after)?;
    Some(value.min(20.0))
}

/// Parses vanilla 1.21+ `tick query` output by deriving TPS from the average
/// milliseconds-per-tick line: tps = min(20, 1000 / mspt).
fn parse_tick_query_tps(response: &str) -> Option<f64> {
    let cleaned = strip_minecraft_formatting(response);
    let mspt = first_float_after(&cleaned, "Average time per tick:")?;
    if mspt <= 0.0 {
        return None;
    }
    Some((1000.0 / mspt).min(20.0))
}

const RCON_TIMEOUT: Duration = Duration::from_millis(900);

/// Runs `command` on the persistent RCON client, lazily (re)connecting. If the
/// connection is missing or the server closed it after a previous command (some
/// servers do this), it reconnects once and retries. Returns `None` only on a
/// genuine connection failure — never conflate "can't reach RCON right now" with
/// "this command is unsupported", or detection will give up prematurely.
fn rcon_run(
    host: &str,
    rcon: &RconConfig,
    client_slot: &mut Option<RconClient>,
    command: &str,
) -> Option<String> {
    for _ in 0..2 {
        if client_slot.is_none() {
            match RconClient::connect(host, rcon.port, &rcon.password, RCON_TIMEOUT) {
                Ok(client) => *client_slot = Some(client),
                Err(_) => return None,
            }
        }
        match client_slot
            .as_mut()
            .and_then(|client| client.command(command).ok())
        {
            Some(response) => return Some(response),
            // Connection went away mid-command: drop it and retry once fresh.
            None => *client_slot = None,
        }
    }
    None
}

/// Retrieves TPS over RCON, reusing a persistent connection (`client_slot`) to
/// avoid reconnecting every poll. The command differs by server software, so we
/// detect which one works once and cache it. Each detection probe uses
/// `rcon_run`'s reconnect-once behavior so a server that closes the socket after
/// the first command can't make us wrongly conclude TPS is unsupported.
pub(in crate::app) fn collect_tps_via_rcon(
    host: &str,
    rcon: &RconConfig,
    state: &mut TpsCommandState,
    client_slot: &mut Option<RconClient>,
) -> Option<f64> {
    match *state {
        TpsCommandState::Unsupported => None,
        TpsCommandState::Paper => {
            rcon_run(host, rcon, client_slot, "tps").and_then(|r| parse_paper_tps(&r))
        }
        TpsCommandState::TickQuery => {
            rcon_run(host, rcon, client_slot, "tick query").and_then(|r| parse_tick_query_tps(&r))
        }
        TpsCommandState::Unknown => {
            // Probe each known command in order; the first that reaches the server
            // and parses out a TPS value pins the cached state. Paper/Spigot/Folia
            // `tps` first, then vanilla 1.21+ `tick query`.
            type TpsParse = fn(&str) -> Option<f64>;
            const PROBES: [(&str, TpsParse, TpsCommandState); 2] = [
                ("tps", parse_paper_tps, TpsCommandState::Paper),
                (
                    "tick query",
                    parse_tick_query_tps,
                    TpsCommandState::TickQuery,
                ),
            ];

            for (command, parse, detected) in PROBES {
                let response = rcon_run(host, rcon, client_slot, command)?;
                if let Some(tps) = parse(&response) {
                    *state = detected;
                    return Some(tps);
                }
            }

            // Every command reached the server and none yields TPS (e.g. old
            // vanilla, which has no TPS command at all).
            *state = TpsCommandState::Unsupported;
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The VarInt/String codec is unit-tested in `mc_protocol`; here we only cover
    // telemetry-specific parsing (MOTD stripping, status JSON extraction, …).

    // --- Minecraft formatting stripping ---

    #[test]
    fn strips_section_sign_codes() {
        assert_eq!(
            strip_minecraft_formatting("\u{00a7}aGreen\u{00a7}r"),
            "Green"
        );
    }

    #[test]
    fn strips_ansi_escape_sequences() {
        assert_eq!(
            strip_minecraft_formatting("\u{001b}[32mTPS\u{001b}[0m"),
            "TPS"
        );
    }

    // --- float extraction ---

    #[test]
    fn first_float_in_reads_leading_number() {
        assert_eq!(first_float_in("  20.0, 19.9"), Some(20.0));
        assert_eq!(first_float_in("abc 5.5"), Some(5.5));
        assert_eq!(first_float_in("no number"), None);
    }

    #[test]
    fn first_float_after_needle() {
        assert_eq!(first_float_after("foo: 12.3 bar", "foo:"), Some(12.3));
        assert_eq!(first_float_after("nothing here", "missing"), None);
    }

    // --- TPS parsing (the bug-prone bit: must read AFTER the colon) ---

    #[test]
    fn parses_paper_tps_first_window() {
        let response = "TPS from last 1m, 5m, 15m: 20.0, 20.0, 19.9";
        assert_eq!(parse_paper_tps(response), Some(20.0));
    }

    #[test]
    fn paper_tps_ignores_interval_labels_before_colon() {
        // Regression guard: the "1m, 5m, 15m" labels precede the colon. Reading a
        // number before the colon would make every server report ~1 TPS.
        let response = "§6TPS from last 1m, 5m, 15m:§a 19.5, 20.0, 20.0";
        assert_eq!(parse_paper_tps(response), Some(19.5));
    }

    #[test]
    fn paper_tps_is_clamped_to_20() {
        // Some forks momentarily report >20; we cap it.
        let response = "TPS from last 1m: 21.4";
        assert_eq!(parse_paper_tps(response), Some(20.0));
    }

    #[test]
    fn paper_tps_returns_none_without_marker() {
        assert_eq!(parse_paper_tps("Unknown command"), None);
    }

    #[test]
    fn parses_tick_query_tps_from_mspt() {
        // 50 ms/tick -> 1000/50 = 20 TPS.
        let response = "Target tick rate: 20.0 per second.\nAverage time per tick: 50.0 ms";
        assert_eq!(parse_tick_query_tps(response), Some(20.0));
    }

    #[test]
    fn tick_query_tps_derived_below_20_when_slow() {
        // 100 ms/tick -> 10 TPS.
        let response = "Average time per tick: 100.0 ms";
        assert_eq!(parse_tick_query_tps(response), Some(10.0));
    }

    #[test]
    fn tick_query_tps_handles_zero_mspt() {
        let response = "Average time per tick: 0.0 ms";
        assert_eq!(parse_tick_query_tps(response), None);
    }

    // --- RAM percentage ---

    #[test]
    fn ram_percent_of_configured_heap() {
        // 1 GiB used of a 2 GiB heap -> 50%.
        let one_gib = 1024u64 * 1024 * 1024;
        let pct = ram_percent_from_bytes(one_gib, Some(2.0)).unwrap();
        assert!((pct - 50.0).abs() < 0.01, "got {pct}");
    }

    #[test]
    fn ram_percent_clamps_and_guards_bad_limits() {
        // Over the limit clamps to 100.
        let huge = 100u64 * 1024 * 1024 * 1024;
        assert_eq!(ram_percent_from_bytes(huge, Some(1.0)), Some(100.0));
        // Non-positive / missing limits yield None rather than dividing by zero.
        assert_eq!(ram_percent_from_bytes(1024, Some(0.0)), None);
        assert_eq!(ram_percent_from_bytes(1024, None), None);
    }

    // --- SLP framing ---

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

    // --- CPU normalization ---

    #[test]
    fn cpu_is_a_share_of_the_whole_machine() {
        // Regression: 3 busy cores on an 8-core box used to clamp to 100%.
        assert!((machine_cpu_percent(300.0, 8) - 37.5).abs() < 1e-9);
        assert!((machine_cpu_percent(50.0, 1) - 50.0).abs() < 1e-9);
        assert_eq!(machine_cpu_percent(900.0, 8), 100.0);
        // A zero count can't divide by zero.
        assert!((machine_cpu_percent(40.0, 0) - 40.0).abs() < 1e-9);
    }

    // --- telemetry target ---

    fn temp_server_dir(properties: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "mserve-telemetry-target-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("server.properties"), properties).unwrap();
        dir
    }

    #[test]
    fn default_target_follows_a_pinned_server_ip() {
        // Regression: a server bound only to its LAN IP was probed on
        // 127.0.0.1 forever and never left `starting`.
        let dir = temp_server_dir("server-ip=192.168.1.10\nserver-port=25570\n");
        let config = RuntimeServerConfig {
            telemetry_host: Some("127.0.0.1".to_string()),
            ..RuntimeServerConfig::default()
        };
        assert_eq!(
            resolve_telemetry_target(&config, &dir),
            ("192.168.1.10".to_string(), 25570)
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_proxys_default_target_follows_its_own_bind() {
        // BUG-059: a proxy pinned to another address doesn't conflict with a
        // server on 127.0.0.1, so probing loopback would take that server for it.
        let dir = temp_server_dir("server-ip=192.168.1.10\nserver-port=25570\n");
        let mut config = RuntimeServerConfig {
            provider: Some(crate::app::support::default_provider_for_file(
                "velocity.jar",
            )),
            ..RuntimeServerConfig::default()
        };
        let mut target = |bind: &str, telemetry_host: &str| {
            std::fs::write(dir.join("velocity.toml"), format!("bind = \"{bind}\"\n")).unwrap();
            config.telemetry_host = Some(telemetry_host.to_string());
            resolve_telemetry_target(&config, &dir)
        };
        let at = |host: &str, port: u16| (host.to_string(), port);
        assert_eq!(target("10.0.0.5:25580", "127.0.0.1"), at("10.0.0.5", 25580));
        assert_eq!(target("0.0.0.0:25580", "127.0.0.1"), at("127.0.0.1", 25580));
        assert_eq!(target("[::]:25580", "127.0.0.1"), at("127.0.0.1", 25580));
        assert_eq!(target("10.0.0.5:25580", "10.0.0.9"), at("10.0.0.9", 25580));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn wildcard_server_ip_and_custom_hosts_are_left_alone() {
        let dir = temp_server_dir("server-ip=0.0.0.0\n");
        let default_config = RuntimeServerConfig::default();
        assert_eq!(
            resolve_telemetry_target(&default_config, &dir).0,
            "127.0.0.1"
        );

        let pinned = temp_server_dir("server-ip=192.168.1.10\n");
        let custom = RuntimeServerConfig {
            telemetry_host: Some("10.0.0.5".to_string()),
            ..RuntimeServerConfig::default()
        };
        assert_eq!(resolve_telemetry_target(&custom, &pinned).0, "10.0.0.5");
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(pinned);
    }

    // --- SLP status JSON parsing (via collect_status_ping's parser) ---
    // The JSON-shape parsing is exercised end-to-end through the fake server in
    // the integration tests below.
}

/// L3 integration: the telemetry pipeline (probe → SLP → RCON TPS) driven against
/// the in-process fake Minecraft server. No JVM, deterministic, runs in ms.
#[cfg(test)]
mod pipeline_tests {
    use super::{collect_status_ping, collect_tps_via_rcon, probe_port};
    use crate::app::RconConfig;
    use crate::app::TpsCommandState;
    use crate::app::support::testkit::{ClosedPort, FakeMinecraftServer, FakeServerConfig};
    use std::time::Duration;

    const TIMEOUT: Duration = Duration::from_millis(800);

    #[test]
    fn probe_detects_a_listening_port() {
        let server = FakeMinecraftServer::start(FakeServerConfig::default());
        assert!(probe_port(&server.host, server.game_port, TIMEOUT));
    }

    #[test]
    fn probe_is_false_for_a_closed_port() {
        let closed = ClosedPort::reserve();
        assert!(!probe_port(
            "127.0.0.1",
            closed.port,
            Duration::from_millis(300)
        ));
    }

    #[test]
    fn slp_reports_players_and_version() {
        let server = FakeMinecraftServer::start(FakeServerConfig {
            players_online: 3,
            players_max: 20,
            version: "1.21.1".to_string(),
            ..FakeServerConfig::default()
        });
        let status = collect_status_ping(&server.host, server.game_port, TIMEOUT);
        assert_eq!(status.players_online, Some(3));
        assert_eq!(status.players_max, Some(20));
        assert_eq!(status.server_version.as_deref(), Some("1.21.1"));
    }

    #[test]
    fn slp_against_dead_port_is_offline_default() {
        let closed = ClosedPort::reserve();
        let status = collect_status_ping("127.0.0.1", closed.port, Duration::from_millis(300));
        assert_eq!(status.server_version, None);
        assert_eq!(status.players_online, None);
    }

    #[test]
    fn tps_via_rcon_paper_path_and_caches_state() {
        let server = FakeMinecraftServer::start(FakeServerConfig {
            tps_response: Some("TPS from last 1m, 5m, 15m: 19.5, 20.0, 20.0".to_string()),
            ..FakeServerConfig::default()
        });
        let rcon = RconConfig {
            port: server.rcon_port.unwrap(),
            password: "secret".to_string(),
        };
        let mut state = TpsCommandState::Unknown;
        let mut client = None;

        let tps = collect_tps_via_rcon(&server.host, &rcon, &mut state, &mut client);
        assert_eq!(tps, Some(19.5));
        // Detection is cached after the first success.
        assert_eq!(state, TpsCommandState::Paper);
    }

    #[test]
    fn tps_via_rcon_falls_through_to_tick_query() {
        let server = FakeMinecraftServer::start(FakeServerConfig {
            tps_response: None, // no Paper `tps` command
            tick_query_response: Some("Average time per tick: 50.0 ms".to_string()),
            ..FakeServerConfig::default()
        });
        let rcon = RconConfig {
            port: server.rcon_port.unwrap(),
            password: "secret".to_string(),
        };
        let mut state = TpsCommandState::Unknown;
        let mut client = None;

        let tps = collect_tps_via_rcon(&server.host, &rcon, &mut state, &mut client);
        assert_eq!(tps, Some(20.0));
        assert_eq!(state, TpsCommandState::TickQuery);
    }

    #[test]
    fn tps_via_rcon_marks_unsupported_when_no_command_works() {
        let server = FakeMinecraftServer::start(FakeServerConfig {
            tps_response: None,
            tick_query_response: None,
            ..FakeServerConfig::default()
        });
        let rcon = RconConfig {
            port: server.rcon_port.unwrap(),
            password: "secret".to_string(),
        };
        let mut state = TpsCommandState::Unknown;
        let mut client = None;

        let tps = collect_tps_via_rcon(&server.host, &rcon, &mut state, &mut client);
        assert_eq!(tps, None);
        assert_eq!(state, TpsCommandState::Unsupported);
    }
}
