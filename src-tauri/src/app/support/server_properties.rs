//! Reading and (idempotently) updating `server.properties`.
//!
//! The app owns the server files, so the most reliable way to get a universal
//! command/telemetry channel is to provision RCON ourselves: ensure
//! `enable-rcon=true`, a free `rcon.port`, and a strong random `rcon.password`.
//! The server binds RCON like its game port (`server-ip`, or all interfaces), so
//! the password is the only thing protecting it on the LAN. This replaces the old
//! approach of writing commands to stdin and scraping interleaved stdout.
//!
//! A user can turn this off per server (mserve.json `rcon_enabled: false`, see
//! `is_rcon_managed`): mserve then turns RCON off once, never provisions or
//! connects to it, and leaves the RCON keys to the user.

use super::super::RconConfig;
use super::core::get_runtime_config;
use super::file_errors::{file_read_error, file_write_error};
use rand::Rng;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::net::TcpListener;
use std::path::{Path, PathBuf};

const PROPERTIES_FILE_NAME: &str = "server.properties";
const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

fn properties_path(directory: &Path) -> PathBuf {
    directory.join(PROPERTIES_FILE_NAME)
}

/// How a `server.properties` file's bytes are encoded on disk.
///
/// Minecraft writes either plain ASCII (older versions escape everything else
/// as `\uXXXX`) or UTF-8, and reads a file that isn't valid UTF-8 as
/// ISO-8859-1. Such a file usually comes from an "ANSI" editor, for example a
/// pasted `§` color code or an accented world name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum PropertiesEncoding {
    Utf8,
    Latin1,
}

/// UTF-16 text (Notepad's "Unicode"), with or without a byte order mark. A
/// real properties file never contains a NUL byte, and Minecraft can't read
/// UTF-16, so mserve leaves such a file alone rather than edit it byte by byte.
fn is_utf16(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) || bytes.contains(&0)
}

fn utf16_error() -> String {
    "server.properties is saved as \"Unicode\" (UTF-16) text, which Minecraft can't read, so the \
     server ignores its settings. mserve left it unchanged. Open it in a text editor and save it \
     again with the encoding set to UTF-8."
        .to_string()
}

/// Decodes `server.properties` the way Minecraft reads it: as UTF-8 when it is
/// valid, otherwise as ISO-8859-1. Every byte is an ISO-8859-1 character
/// (U+0000 to U+00FF), so the fallback is lossless and `encode_properties`
/// turns the text back into the same bytes.
pub(in crate::app) fn decode_properties(
    bytes: &[u8],
) -> Result<(String, PropertiesEncoding), String> {
    if is_utf16(bytes) {
        return Err(utf16_error());
    }
    Ok(match std::str::from_utf8(bytes) {
        Ok(text) => (text.to_string(), PropertiesEncoding::Utf8),
        Err(_) => (
            bytes.iter().map(|&byte| char::from(byte)).collect(),
            PropertiesEncoding::Latin1,
        ),
    })
}

/// Encodes text for a `server.properties` in `encoding`. A character
/// ISO-8859-1 can't hold becomes a `\uXXXX` escape, which every Minecraft
/// version reads back as that character.
pub(in crate::app) fn encode_properties(text: &str, encoding: PropertiesEncoding) -> Vec<u8> {
    match encoding {
        PropertiesEncoding::Utf8 => text.as_bytes().to_vec(),
        PropertiesEncoding::Latin1 => {
            let mut out = Vec::with_capacity(text.len());
            for ch in text.chars() {
                match u8::try_from(u32::from(ch)) {
                    Ok(byte) => out.push(byte),
                    Err(_) => out.extend_from_slice(java_unicode_escape(ch).as_bytes()),
                }
            }
            out
        }
    }
}

/// Encodes the config editor's text for the `server.properties` at `path` in
/// the encoding that file already uses, so a save never changes how Minecraft
/// reads the values the user didn't touch. A new file is UTF-8.
pub(in crate::app) fn encode_properties_like_file(
    path: &Path,
    text: &str,
) -> Result<Vec<u8>, String> {
    let encoding = match fs::read(path) {
        Ok(bytes) => decode_properties(&bytes)?.1,
        Err(err) if err.kind() == io::ErrorKind::NotFound => PropertiesEncoding::Utf8,
        Err(err) => return Err(file_read_error(PROPERTIES_FILE_NAME, &err)),
    };
    Ok(encode_properties(text, encoding))
}

/// `ch` as Java `.properties` `\uXXXX` escapes (a surrogate pair outside the BMP).
fn java_unicode_escape(ch: char) -> String {
    let mut units = [0u16; 2];
    ch.encode_utf16(&mut units)
        .iter()
        .map(|unit| format!(r"\u{unit:04X}"))
        .collect()
}

/// Splits the start of a property entry into `(key, value)` the way Java's
/// `Properties` does: leading whitespace is skipped, `#` and `!` start a
/// comment, and the key ends at the first `=`, `:` or whitespace. Escapes are
/// not decoded; the keys mserve touches never contain any.
fn split_property(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let line = line.trim_ascii_start();
    if line.is_empty() || line[0] == b'#' || line[0] == b'!' {
        return None;
    }
    let key_end = line
        .iter()
        .position(|byte| matches!(byte, b'=' | b':' | b' ' | b'\t' | b'\x0c'))
        .unwrap_or(line.len());
    let mut rest = line[key_end..].trim_ascii_start();
    if let Some((first, tail)) = rest.split_first()
        && (*first == b'=' || *first == b':')
    {
        rest = tail;
    }
    Some((&line[..key_end], rest.trim_ascii()))
}

/// A line ending in an odd number of backslashes continues on the next one.
fn continues_on_next_line(body: &[u8]) -> bool {
    body.iter().rev().take_while(|byte| **byte == b'\\').count() % 2 == 1
}

/// One physical line of a `server.properties`.
struct PhysicalLine<'a> {
    /// The line including its `\n` or `\r\n` ending (none on a last line without one).
    full: &'a [u8],
    /// The line without its ending.
    body: &'a [u8],
    /// Part of the previous line's value (that line ended in a backslash).
    is_continuation: bool,
    /// Key and value when this line starts a property entry.
    entry: Option<(&'a [u8], &'a [u8])>,
}

fn physical_lines(bytes: &[u8]) -> impl Iterator<Item = PhysicalLine<'_>> {
    let mut continues = false;
    bytes
        .split_inclusive(|byte| *byte == b'\n')
        .enumerate()
        .map(move |(index, full)| {
            let without_lf = full.strip_suffix(b"\n").unwrap_or(full);
            let body = without_lf.strip_suffix(b"\r").unwrap_or(without_lf);
            let is_continuation = continues;
            let logical = match index {
                0 => body.strip_prefix(UTF8_BOM).unwrap_or(body),
                _ => body,
            };
            let entry = if is_continuation {
                None
            } else {
                split_property(logical)
            };
            // Comments and blank lines never continue; values do.
            continues = (is_continuation || entry.is_some()) && continues_on_next_line(body);
            PhysicalLine {
                full,
                body,
                is_continuation,
                entry,
            }
        })
}

/// Reads a single non-empty property value (trimmed) from `server.properties`.
pub(in crate::app) fn read_property(directory: &Path, key: &str) -> Option<String> {
    let bytes = fs::read(properties_path(directory)).ok()?;
    let (text, _) = decode_properties(&bytes).ok()?;
    physical_lines(text.as_bytes())
        .filter_map(|line| line.entry)
        .find(|(found_key, value)| {
            found_key.eq_ignore_ascii_case(key.as_bytes()) && !value.is_empty()
        })
        // Split at ASCII bytes of valid UTF-8, so the value is valid UTF-8 too.
        .and_then(|(_, value)| std::str::from_utf8(value).ok().map(str::to_string))
}

/// Reads an already-provisioned RCON config from `server.properties` without
/// modifying anything. Used to adopt servers we did not start.
pub(in crate::app) fn read_rcon_config(directory: &Path) -> Option<RconConfig> {
    let enabled = read_property(directory, "enable-rcon")
        .is_some_and(|value| value.eq_ignore_ascii_case("true"));
    if !enabled {
        return None;
    }
    let port = read_property(directory, "rcon.port")
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|port| *port > 0)?;
    let password = read_property(directory, "rcon.password").filter(|value| !value.is_empty())?;
    Some(RconConfig { port, password })
}

/// The keys `ensure_rcon_enabled` sets on every start, with the value it
/// writes. While mserve manages RCON, any other value would be undone silently
/// on the next start, so the save commands don't write it.
pub(in crate::app) const MSERVE_MANAGED_PROPERTIES: [(&str, &str); 2] =
    [("enable-rcon", "true"), ("broadcast-rcon-to-ops", "false")];

const MANAGED_RCON_REASON: &str = "mserve manages RCON and sets it every time the server starts. To change it, turn off \"Let mserve use RCON\" in this server's RCON settings first.";

/// Whether mserve manages RCON for the server in `directory`: on unless its
/// mserve.json says `rcon_enabled: false`. A missing or unreadable mserve.json
/// counts as on, the default.
pub(in crate::app) fn is_rcon_managed(directory: &Path) -> bool {
    get_runtime_config(directory)
        .ok()
        .is_none_or(|config| config.rcon_enabled())
}

/// Turns RCON off in `server.properties` when the user stops mserve managing
/// it. RCON is off by default, so a server without the file is left alone. The
/// port and password stay, so turning it back on reuses them.
pub(in crate::app) fn disable_rcon(directory: &Path) -> Result<(), String> {
    if !properties_path(directory).is_file() {
        return Ok(());
    }
    apply_properties(directory, &[("enable-rcon", "false".to_string())])
}

/// Refuses setting a key mserve manages to a value it would undo on the next start.
pub(in crate::app) fn check_managed_property(key: &str, value: &str) -> Result<(), String> {
    match MSERVE_MANAGED_PROPERTIES
        .iter()
        .find(|(managed, _)| managed.eq_ignore_ascii_case(key.trim()))
    {
        Some((managed, forced)) if !value.trim().eq_ignore_ascii_case(forced) => Err(format!(
            "{managed} can't be set to \"{}\" here. {MANAGED_RCON_REASON}",
            value.trim()
        )),
        _ => Ok(()),
    }
}

/// The value (trimmed, possibly empty) of the last `key` entry in
/// `server.properties` text: the one Minecraft uses when a key repeats.
fn last_property_value(text: &str, key: &str) -> Option<String> {
    physical_lines(text.as_bytes())
        .filter_map(|line| line.entry)
        .filter(|(found_key, _)| found_key.eq_ignore_ascii_case(key.as_bytes()))
        .last()
        .map(|(_, value)| String::from_utf8_lossy(value).into_owned())
}

/// Prepares a whole-file `server.properties` save: a key mserve manages that
/// `next` would change to anything but the value mserve sets keeps its value
/// from `current` (or mserve's, when the file has none). Returns the text to
/// save and, when a key was kept, a warning saying so. A file mserve hasn't
/// provisioned yet saves as it is when those keys are left alone.
pub(in crate::app) fn keep_managed_properties(
    current: &str,
    next: String,
) -> (String, Option<String>) {
    let mut kept: Vec<(&str, String)> = Vec::new();
    for (key, forced) in MSERVE_MANAGED_PROPERTIES {
        let current_value = last_property_value(current, key);
        let next_value = last_property_value(&next, key);
        if next_value == current_value
            || next_value.is_some_and(|value| value.eq_ignore_ascii_case(forced))
        {
            continue;
        }
        let value = current_value
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| forced.to_string());
        kept.push((key, value));
    }
    if kept.is_empty() {
        return (next, None);
    }

    let text = String::from_utf8_lossy(&apply_updates(next.as_bytes(), &kept)).into_owned();
    let kept_list = kept
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(" and ");
    let warning =
        format!("server.properties was saved, but mserve kept {kept_list}. {MANAGED_RCON_REASON}");
    (text, Some(warning))
}

/// Ensures RCON is enabled with a port + password, reusing any existing valid
/// values and only writing when something is missing/incorrect. Returns the
/// effective config. The file is created if it does not exist yet (the server
/// fills in the remaining defaults on first launch).
pub(in crate::app) fn ensure_rcon_enabled(directory: &Path) -> Result<RconConfig, String> {
    let existing_port = read_property(directory, "rcon.port")
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|port| *port > 0);
    let existing_password =
        read_property(directory, "rcon.password").filter(|value| !value.is_empty());
    let enabled = read_property(directory, "enable-rcon")
        .is_some_and(|value| value.eq_ignore_ascii_case("true"));
    let broadcast_silenced = read_property(directory, "broadcast-rcon-to-ops")
        .is_some_and(|value| value.eq_ignore_ascii_case("false"));

    let port = existing_port.unwrap_or_else(free_loopback_port);
    let password = existing_password.clone().unwrap_or_else(generate_password);

    let needs_write =
        !enabled || existing_port.is_none() || existing_password.is_none() || !broadcast_silenced;

    if needs_write {
        let updates = [
            ("enable-rcon", "true".to_string()),
            ("rcon.port", port.to_string()),
            ("rcon.password", password.clone()),
            ("broadcast-rcon-to-ops", "false".to_string()),
        ];
        apply_properties(directory, &updates)?;
    }

    Ok(RconConfig { port, password })
}

/// Sets each `(key, value)` in `server.properties` exactly once, appending
/// missing keys. Values are given in `.properties` form (`\u00A7`, `\\`).
///
/// The file is edited as raw bytes, not decoded and re-encoded: every line
/// mserve doesn't change keeps its exact bytes, encoding, comments, order and
/// line endings, and the lines it writes are plain ASCII, which reads the same
/// in UTF-8 and ISO-8859-1. A missing file is created, an unchanged file is not
/// rewritten, and a UTF-16 file is refused untouched.
pub(in crate::app) fn apply_properties(
    directory: &Path,
    updates: &[(&str, String)],
) -> Result<(), String> {
    let path = properties_path(directory);
    let existing = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(err) => return Err(file_read_error(PROPERTIES_FILE_NAME, &err)),
    };
    if is_utf16(&existing) {
        return Err(utf16_error());
    }
    let updated = apply_updates(&existing, updates);
    if updated == existing {
        return Ok(());
    }
    fs::write(&path, updated).map_err(|err| file_write_error(PROPERTIES_FILE_NAME, &err))
}

fn apply_updates(existing: &[u8], updates: &[(&str, String)]) -> Vec<u8> {
    let newline: &[u8] = if existing.windows(2).any(|pair| pair == b"\r\n") {
        b"\r\n"
    } else {
        b"\n"
    };
    let mut out = Vec::with_capacity(existing.len() + 128);
    let mut written: HashSet<String> = HashSet::new();
    // The continuation lines of a replaced value belong to the old value.
    let mut dropping_continuation = false;

    for line in physical_lines(existing) {
        if line.is_continuation {
            if !dropping_continuation {
                out.extend_from_slice(line.full);
            }
            continue;
        }
        dropping_continuation = false;
        let update = line.entry.and_then(|(key, _)| {
            updates
                .iter()
                .find(|(update_key, _)| update_key.as_bytes().eq_ignore_ascii_case(key))
        });
        let Some((key, value)) = update else {
            out.extend_from_slice(line.full);
            continue;
        };
        if line.body.starts_with(UTF8_BOM) {
            out.extend_from_slice(UTF8_BOM);
        }
        out.extend_from_slice(property_line(key, value).as_bytes());
        out.extend_from_slice(&line.full[line.body.len()..]);
        dropping_continuation = continues_on_next_line(line.body);
        written.insert(key.to_ascii_lowercase());
    }

    for (key, value) in updates {
        if !written.insert(key.to_ascii_lowercase()) {
            continue;
        }
        if !out.is_empty() && !out.ends_with(b"\n") {
            out.extend_from_slice(newline);
        }
        out.extend_from_slice(property_line(key, value).as_bytes());
        out.extend_from_slice(newline);
    }
    out
}

/// `key=value` as one plain-ASCII line. Backslashes are left alone (the value
/// is already in `.properties` form); a raw line break, which would otherwise
/// start a new property, and anything outside printable ASCII, whose bytes
/// would depend on the file's encoding, become escapes.
fn property_line(key: &str, value: &str) -> String {
    let mut line = format!("{key}=");
    for ch in value.chars() {
        match ch {
            '\n' => line.push_str(r"\n"),
            '\r' => line.push_str(r"\r"),
            '\t' | ' '..='~' => line.push(ch),
            _ => line.push_str(&java_unicode_escape(ch)),
        }
    }
    line
}

/// Asks the OS for a free loopback TCP port by binding to port 0 and reading the
/// assignment back. There is a tiny race before the server claims it, which is
/// acceptable for a local-only RCON port.
fn free_loopback_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .ok()
        .and_then(|listener| listener.local_addr().ok())
        .map_or(25575, |address| address.port())
}

/// Updates (or appends) the `server-port` key in `server.properties`.
pub(in crate::app) fn set_server_port(directory: &Path, port: u16) -> Result<(), String> {
    let updates = [("server-port", port.to_string())];
    apply_properties(directory, &updates)
}

fn generate_password() -> String {
    rand::thread_rng()
        .sample_iter(&rand::distributions::Alphanumeric)
        .take(24)
        .map(char::from)
        .collect()
}

/// Escapes a value for a `.properties` file the way Java's `Properties.store`
/// does, so the server reads back exactly `value`: backslashes and control
/// characters are escaped, a leading space survives as `\ `, and anything outside
/// printable ASCII becomes a `\uXXXX` escape (the server may read the file as
/// ISO-8859-1). This matches the MOTD editor, which stores `§` as `§`.
pub(in crate::app) fn escape_property_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for (index, ch) in value.chars().enumerate() {
        match ch {
            '\\' => out.push_str(r"\\"),
            '\n' => out.push_str(r"\n"),
            '\r' => out.push_str(r"\r"),
            '\t' => out.push_str(r"\t"),
            '\u{c}' => out.push_str(r"\f"),
            ' ' if index == 0 => out.push_str(r"\ "),
            ' '..='~' => out.push(ch),
            _ => out.push_str(&java_unicode_escape(ch)),
        }
    }
    out
}

/// Decodes a raw `.properties` value the way Java's `Properties.load` does:
/// `\uXXXX` becomes that UTF-16 unit, `\t`, `\n`, `\r` and `\f` become their
/// control characters, and any other escaped character stands for itself. The
/// inverse of `escape_property_value`.
pub(in crate::app) fn unescape_property_value(raw: &str) -> String {
    let mut units: Vec<u16> = Vec::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        let decoded = match ch {
            '\\' => match chars.next() {
                Some('u') => {
                    let hex: String = chars.by_ref().take(4).collect();
                    let well_formed =
                        hex.len() == 4 && hex.chars().all(|digit| digit.is_ascii_hexdigit());
                    match u16::from_str_radix(&hex, 16) {
                        Ok(unit) if well_formed => {
                            units.push(unit);
                            continue;
                        }
                        // Java rejects a malformed escape; keep the text as is.
                        _ => {
                            units.extend("\\u".encode_utf16());
                            units.extend(hex.encode_utf16());
                            continue;
                        }
                    }
                }
                Some('t') => '\t',
                Some('n') => '\n',
                Some('r') => '\r',
                Some('f') => '\u{c}',
                Some(other) => other,
                None => break,
            },
            other => other,
        };
        let mut buf = [0u16; 2];
        units.extend_from_slice(decoded.encode_utf16(&mut buf));
    }
    String::from_utf16_lossy(&units)
}

/// Writes `motd=<motd>` when `server.properties` has no MOTD yet (no file, no
/// key, or an empty value). Creates the file if needed; the server fills in the
/// rest of its defaults on first launch. Returns whether anything was written.
pub(in crate::app) fn ensure_default_motd(directory: &Path, motd: &str) -> Result<bool, String> {
    if motd.trim().is_empty() {
        return Ok(false);
    }
    // Best effort: a file mserve can't open, or one in UTF-16 (which Minecraft
    // can't read either), is left alone. Starting the server reports it.
    match fs::read(properties_path(directory)) {
        Ok(bytes) if is_utf16(&bytes) => return Ok(false),
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return Ok(false),
    }
    if read_property(directory, "motd").is_some() {
        return Ok(false);
    }
    apply_properties(directory, &[("motd", escape_property_value(motd))])?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensure_rcon_enabled_writes_every_managed_property_value() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            properties_path(dir.path()),
            "enable-rcon=false\nbroadcast-rcon-to-ops=true\n",
        )
        .unwrap();
        ensure_rcon_enabled(dir.path()).unwrap();
        for (key, forced) in MSERVE_MANAGED_PROPERTIES {
            assert_eq!(read_property(dir.path(), key).as_deref(), Some(forced));
            assert!(check_managed_property(key, forced).is_ok());
        }
    }

    #[test]
    fn escape_keeps_plain_ascii() {
        assert_eq!(escape_property_value("My Server 2"), "My Server 2");
    }

    #[test]
    fn escape_handles_backslash_leading_space_and_unicode() {
        assert_eq!(escape_property_value(r"a\b"), r"a\\b");
        assert_eq!(escape_property_value("  hi"), r"\  hi");
        assert_eq!(
            escape_property_value("\u{a7}aCaf\u{e9}"),
            format!("{}aCaf{}", unicode_escape("00A7"), unicode_escape("00E9"))
        );
        // Characters outside the BMP become a UTF-16 surrogate pair.
        assert_eq!(
            escape_property_value("\u{1F642}"),
            format!("{}{}", unicode_escape("D83D"), unicode_escape("DE42"))
        );
    }

    #[test]
    fn unescape_reverses_escape() {
        for value in [
            "survival",
            r"a\b",
            "  hi",
            "\u{a7}aCaf\u{e9}",
            "\u{1F642}",
            "tab\there",
        ] {
            assert_eq!(
                unescape_property_value(&escape_property_value(value)),
                value
            );
        }
        assert_eq!(unescape_property_value(r"a\:b\=c"), "a:b=c");
        // A malformed `\u` escape is kept as text.
        assert_eq!(unescape_property_value(r"x\u12"), r"x\u12");
        assert_eq!(unescape_property_value(r"x\u+0e9"), r"x\u+0e9");
    }

    /// `\u` followed by `hex`, spelled out so the expectation stays readable.
    fn unicode_escape(hex: &str) -> String {
        format!(r"\u{hex}")
    }

    #[test]
    fn default_motd_creates_the_file_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        assert!(ensure_default_motd(dir.path(), "Survival").unwrap());
        assert_eq!(
            fs::read_to_string(dir.path().join("server.properties")).unwrap(),
            "motd=Survival\n"
        );
    }

    #[test]
    fn default_motd_never_replaces_an_existing_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.properties");
        fs::write(&path, "motd=Hello there\nserver-port=25570\n").unwrap();
        assert!(!ensure_default_motd(dir.path(), "Survival").unwrap());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "motd=Hello there\nserver-port=25570\n"
        );
    }

    #[test]
    fn default_motd_is_added_to_a_latin1_file_without_touching_its_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.properties");
        let latin1 = b"server-port=25570\nlevel-name=Caf\xe9\n".to_vec();
        fs::write(&path, &latin1).unwrap();
        assert!(ensure_default_motd(dir.path(), "Survival").unwrap());
        let mut expected = latin1;
        expected.extend_from_slice(b"motd=Survival\n");
        assert_eq!(fs::read(&path).unwrap(), expected);
    }

    #[test]
    fn default_motd_leaves_a_utf16_file_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.properties");
        let utf16 = utf16_le_with_bom("server-port=25570\n");
        fs::write(&path, &utf16).unwrap();
        assert!(!ensure_default_motd(dir.path(), "Survival").unwrap());
        assert_eq!(fs::read(&path).unwrap(), utf16);
    }

    /// What Notepad writes for "Unicode": UTF-16LE with a byte order mark.
    fn utf16_le_with_bom(text: &str) -> Vec<u8> {
        let mut bytes = vec![0xFF, 0xFE];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        bytes
    }

    /// A `server.properties` saved as ISO-8859-1 (0xE9 = e-acute, 0xA7 = the
    /// section sign of a color code), which is not valid UTF-8. Returns the
    /// path and the exact bytes written.
    fn write_latin1_properties(dir: &Path) -> (PathBuf, Vec<u8>) {
        let path = dir.join("server.properties");
        let latin1 = b"#Minecraft server properties\nlevel-name=Caf\xe9\nmotd=\xa7aWelcome\nonline-mode=true\nwhite-list=true\nserver-port=25570\n".to_vec();
        fs::write(&path, &latin1).unwrap();
        (path, latin1)
    }

    /// Writes `content` as server.properties, applies `updates` and returns the file's bytes.
    fn apply_to(content: &[u8], updates: &[(&str, &str)]) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.properties");
        fs::write(&path, content).unwrap();
        let updates: Vec<(&str, String)> = updates
            .iter()
            .map(|(key, value)| (*key, (*value).to_string()))
            .collect();
        apply_properties(dir.path(), &updates).unwrap();
        fs::read(&path).unwrap()
    }

    #[test]
    fn ensure_rcon_enabled_keeps_every_byte_of_a_latin1_file() {
        let dir = tempfile::tempdir().unwrap();
        let (path, latin1) = write_latin1_properties(dir.path());
        let config = ensure_rcon_enabled(dir.path()).unwrap();

        let written = fs::read(&path).unwrap();
        assert!(
            written.starts_with(&latin1),
            "original lines must be untouched"
        );
        let added = String::from_utf8(written[latin1.len()..].to_vec()).unwrap();
        assert_eq!(
            added,
            format!(
                "enable-rcon=true\nrcon.port={}\nrcon.password={}\nbroadcast-rcon-to-ops=false\n",
                config.port, config.password
            )
        );

        // The provisioned config is read back, so the next start reuses it
        // without writing again.
        let again = ensure_rcon_enabled(dir.path()).unwrap();
        assert_eq!((again.port, again.password), (config.port, config.password));
        assert_eq!(fs::read(&path).unwrap(), written);
    }

    #[test]
    fn set_server_port_changes_only_its_line_in_a_latin1_file() {
        let dir = tempfile::tempdir().unwrap();
        let (path, latin1) = write_latin1_properties(dir.path());
        set_server_port(dir.path(), 25571).unwrap();
        let mut want = latin1;
        let at = want.windows(5).position(|w| w == b"25570").unwrap();
        want[at..at + 5].copy_from_slice(b"25571");
        assert_eq!(fs::read(&path).unwrap(), want);
        assert_eq!(
            read_property(dir.path(), "level-name").unwrap(),
            "Caf\u{e9}"
        );
    }

    #[test]
    fn a_utf16_file_is_refused_and_left_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.properties");
        let utf16 = utf16_le_with_bom("level-name=world\nserver-port=25570\n");
        fs::write(&path, &utf16).unwrap();

        let err = ensure_rcon_enabled(dir.path()).unwrap_err();
        assert!(err.contains("UTF-16"), "{err}");
        assert!(set_server_port(dir.path(), 25571).is_err());
        assert_eq!(fs::read(&path).unwrap(), utf16);
    }

    #[test]
    fn crlf_line_endings_are_kept_and_used_for_new_keys() {
        assert_eq!(
            apply_to(
                b"a=1\r\nserver-port=1\r\n",
                &[("server-port", "2"), ("motd", "hi")]
            ),
            b"a=1\r\nserver-port=2\r\nmotd=hi\r\n"
        );
    }

    #[test]
    fn a_last_line_without_a_newline_is_not_glued_to_a_new_key() {
        assert_eq!(
            apply_to(b"motd=x", &[("server-port", "2")]),
            b"motd=x\nserver-port=2\n"
        );
    }

    #[test]
    fn a_utf8_bom_is_kept_and_the_first_key_still_matches() {
        assert_eq!(
            apply_to(
                b"\xEF\xBB\xBFserver-port=1\nmotd=x\n",
                &[("server-port", "2")]
            ),
            b"\xEF\xBB\xBFserver-port=2\nmotd=x\n"
        );
    }

    #[test]
    fn written_values_are_ascii_and_stay_on_one_line() {
        assert_eq!(
            apply_to(
                b"motd=x\n",
                &[("motd", "\u{a7}aCaf\u{e9}\nenable-rcon=false")]
            ),
            format!(
                "motd={}aCaf{}{}enable-rcon=false\n",
                unicode_escape("00A7"),
                unicode_escape("00E9"),
                r"\n"
            )
            .as_bytes()
        );
    }

    #[test]
    fn a_continued_value_is_replaced_whole_and_comments_are_not_keys() {
        assert_eq!(
            apply_to(
                b"# server-port=1\nmotd=one \\\n  server-port=7\nlevel-name=w\n",
                &[("motd", "new"), ("server-port", "2")]
            ),
            b"# server-port=1\nmotd=new\nlevel-name=w\nserver-port=2\n"
        );
    }

    #[test]
    fn colon_and_space_separators_are_recognized() {
        assert_eq!(
            apply_to(
                b"server-port: 1\nmotd = x\n",
                &[("server-port", "2"), ("motd", "y")]
            ),
            b"server-port=2\nmotd=y\n"
        );
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("server.properties"),
            "server-ip : 10.0.0.5\n",
        )
        .unwrap();
        assert_eq!(read_property(dir.path(), "server-ip").unwrap(), "10.0.0.5");
    }

    #[cfg(windows)]
    #[test]
    // Windows-only test: clearing the read-only attribute doesn't widen access there.
    #[allow(clippy::permissions_set_readonly_false)]
    fn a_read_only_file_is_only_an_error_when_something_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.properties");
        fs::write(&path, "server-port=25570\n").unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions.clone()).unwrap();

        let unchanged = set_server_port(dir.path(), 25570);
        let changed = set_server_port(dir.path(), 25571);

        permissions.set_readonly(false);
        fs::set_permissions(&path, permissions).unwrap();
        assert_eq!(unchanged, Ok(()));
        let err = changed.unwrap_err();
        assert!(
            err.starts_with("mserve doesn't have permission to change server.properties"),
            "{err}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "server-port=25570\n");
    }

    #[test]
    fn decoding_and_encoding_a_latin1_file_gives_back_the_same_bytes() {
        let bytes: Vec<u8> = (1..=255).collect();
        let (text, encoding) = decode_properties(&bytes).unwrap();
        assert_eq!(encoding, PropertiesEncoding::Latin1);
        assert_eq!(encode_properties(&text, encoding), bytes);
    }

    #[test]
    fn the_editor_saves_in_the_encoding_already_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.properties");

        // A new file is UTF-8.
        assert_eq!(
            encode_properties_like_file(&path, "motd=Caf\u{e9}\n").unwrap(),
            "motd=Caf\u{e9}\n".as_bytes()
        );

        // A Latin-1 file stays Latin-1; what Latin-1 can't hold is escaped.
        let (path, _) = write_latin1_properties(dir.path());
        assert_eq!(
            encode_properties_like_file(&path, "motd=Caf\u{e9} \u{20ac}\n").unwrap(),
            format!("motd=Caf\u{e9} {}\n", unicode_escape("20AC"))
                .chars()
                .map(|ch| u8::try_from(u32::from(ch)).unwrap())
                .collect::<Vec<u8>>()
        );

        // A UTF-16 file is refused.
        fs::write(&path, utf16_le_with_bom("motd=x\n")).unwrap();
        assert!(encode_properties_like_file(&path, "motd=y\n").is_err());
    }

    #[test]
    fn ensure_rcon_enabled_creates_the_file_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let config = ensure_rcon_enabled(dir.path()).unwrap();
        let stored = read_rcon_config(dir.path()).unwrap();
        assert_eq!(
            (stored.port, stored.password),
            (config.port, config.password)
        );
    }

    #[test]
    fn default_motd_fills_an_empty_value_and_keeps_other_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.properties");
        fs::write(&path, "# generated\nmotd=\nserver-port=25570\n").unwrap();
        assert!(ensure_default_motd(dir.path(), "Caf\u{e9}").unwrap());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!(
                "# generated\nmotd=Caf{}\nserver-port=25570\n",
                unicode_escape("00E9")
            )
        );
    }
}
