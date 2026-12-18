//! TPS over RCON, from the Paper or TickQuery command.

use crate::app::support::rcon::RconClient;
use crate::app::{RconConfig, TpsCommandState};
use std::time::Duration;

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

/// Retrieves TPS over RCON (no external protocol exposes it), reusing a
/// persistent connection (`client_slot`) to avoid reconnecting every poll. The
/// command differs by server software, so we detect which one works once and
/// cache it. Each detection probe uses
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

    // The VarInt/String codec is unit-tested in `mc_protocol`; status JSON
    // parsing runs against the fake server in `pipeline_tests`.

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
}
