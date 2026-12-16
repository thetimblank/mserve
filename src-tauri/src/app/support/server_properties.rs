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
use super::core::{get_runtime_config, replace_file};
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

/// Splits a logical line into its raw `(key, value)`: the key ends at the first
/// unescaped `=`, `:` or whitespace.
fn split_entry(text: &[u8]) -> (&[u8], &[u8]) {
    let mut escaped = false;
    let key_end = text
        .iter()
        .position(|&byte| {
            let ends_key = !escaped && matches!(byte, b'=' | b':' | b' ' | b'\t' | b'\x0c');
            escaped = byte == b'\\' && !escaped;
            ends_key
        })
        .unwrap_or(text.len());
    let rest = text[key_end..].trim_ascii_start();
    let value = match rest.split_first() {
        Some((b'=' | b':', tail)) => tail.trim_ascii_start(),
        _ => rest,
    };
    (&text[..key_end], value)
}

/// A line ending in an odd number of backslashes continues on the next one.
fn continues_on_next_line(line: &[u8]) -> bool {
    line.iter().rev().take_while(|byte| **byte == b'\\').count() % 2 == 1
}

/// Splits off the first physical line, as `(content, line ending, rest)`. Java
/// ends a line at `\n`, `\r\n` or a lone `\r`.
fn split_physical_line(bytes: &[u8]) -> (&[u8], &[u8], &[u8]) {
    let content_end = bytes
        .iter()
        .position(|byte| matches!(byte, b'\n' | b'\r'))
        .unwrap_or(bytes.len());
    let (content, rest) = bytes.split_at(content_end);
    let ending_len = if rest.starts_with(b"\r\n") {
        2
    } else {
        rest.len().min(1)
    };
    let (ending, rest) = rest.split_at(ending_len);
    (content, ending, rest)
}

/// One logical line of a `server.properties`: a comment, a blank line, or a
/// property entry with the lines it continues on.
struct LogicalLine<'a> {
    /// The exact bytes of all its physical lines, including their endings.
    full: &'a [u8],
    /// The ending of its last physical line (empty at the end of the file).
    ending: &'a [u8],
    /// The entry's text with its continuation lines joined, still escaped.
    /// Empty for a comment or a blank line.
    text: Vec<u8>,
}

impl LogicalLine<'_> {
    /// The decoded key and value, when this line is a property entry.
    fn entry(&self) -> Option<(String, String)> {
        if self.text.is_empty() {
            return None;
        }
        let decode = |raw: &[u8]| unescape_property_value(&String::from_utf8_lossy(raw));
        let (key, value) = split_entry(&self.text);
        Some((decode(key), decode(value)))
    }
}

/// Splits a `server.properties` into the lines Java's `Properties.load` sees.
/// Every reader and the writer go through this, so they agree with the server.
fn logical_lines(bytes: &[u8]) -> impl Iterator<Item = LogicalLine<'_>> {
    let mut remaining = bytes;
    std::iter::from_fn(move || {
        if remaining.is_empty() {
            return None;
        }
        let start = remaining;
        let mut text = Vec::new();
        loop {
            let (content, ending, rest) = split_physical_line(remaining);
            remaining = rest;
            let content = content.trim_ascii_start();
            let is_comment = text.is_empty() && matches!(content.first(), Some(b'#' | b'!'));
            let continues = !is_comment && continues_on_next_line(content);
            if !is_comment {
                text.extend_from_slice(&content[..content.len() - usize::from(continues)]);
            }
            // A line with only a backslash is blank, it doesn't start an entry.
            if !continues || text.is_empty() || remaining.is_empty() {
                return Some(LogicalLine {
                    full: &start[..start.len() - remaining.len()],
                    ending,
                    text,
                });
            }
        }
    })
}

/// `bytes` split after a UTF-8 byte order mark, if there is one.
fn split_bom(bytes: &[u8]) -> (&[u8], &[u8]) {
    let bom_len = if bytes.starts_with(UTF8_BOM) {
        UTF8_BOM.len()
    } else {
        0
    };
    bytes.split_at(bom_len)
}

/// The value (possibly empty) the server reads for `key` from
/// `server.properties` text: keys are case-sensitive, the last entry of a
/// repeated key wins, escapes are decoded and trailing whitespace is kept.
fn property_value(text: &str, key: &str) -> Option<String> {
    logical_lines(split_bom(text.as_bytes()).1)
        .filter_map(|line| line.entry())
        .filter(|(found_key, _)| found_key == key)
        .last()
        .map(|(_, value)| value)
}

/// Reads a single non-empty property value from `server.properties`, without
/// the whitespace around it. Minecraft does keep that whitespace (`25570 ` is no
/// number to it), but mserve deliberately tolerates it.
pub(in crate::app) fn read_property(directory: &Path, key: &str) -> Option<String> {
    let value = read_untrimmed_property(directory, key)?;
    Some(value.trim().to_string()).filter(|value| !value.is_empty())
}

/// Like [`read_property`], but exactly the value the server sees. For the keys
/// mserve itself sets, where it has to notice a value the server would reject.
fn read_untrimmed_property(directory: &Path, key: &str) -> Option<String> {
    let bytes = fs::read(properties_path(directory)).ok()?;
    let (text, _) = decode_properties(&bytes).ok()?;
    property_value(&text, key).filter(|value| !value.is_empty())
}

/// Reads an already-provisioned RCON config from `server.properties` without
/// modifying anything. Used to adopt servers we did not start.
pub(in crate::app) fn read_rcon_config(directory: &Path) -> Option<RconConfig> {
    let enabled = read_untrimmed_property(directory, "enable-rcon")
        .is_some_and(|value| value.eq_ignore_ascii_case("true"));
    if !enabled {
        return None;
    }
    let port = read_untrimmed_property(directory, "rcon.port")
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|port| *port > 0)?;
    let password =
        read_untrimmed_property(directory, "rcon.password").filter(|value| !value.is_empty())?;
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
        let current_value = property_value(current, key);
        let next_value = property_value(&next, key);
        if next_value == current_value
            || next_value.is_some_and(|value| value.eq_ignore_ascii_case(forced))
        {
            continue;
        }
        let value = current_value
            .filter(|value| !value.is_empty())
            .map_or_else(|| forced.to_string(), |value| escape_property_value(&value));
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

/// Prepares a whole-file `server.properties` save: the RCON port and password
/// keep their value from `current` when `next` lacks them or still has the ones
/// in `loaded`, the text the editor read. A start may have set them since. Any
/// other value is the user's own edit and is saved.
pub(in crate::app) fn keep_rcon_credentials(
    current: &str,
    loaded: Option<&str>,
    next: String,
) -> String {
    let mut kept: Vec<(&str, String)> = Vec::new();
    for key in ["rcon.port", "rcon.password"] {
        let Some(current_value) = property_value(current, key) else {
            continue;
        };
        let next_value = property_value(&next, key);
        let edited = next_value.is_some()
            && loaded.is_none_or(|loaded| property_value(loaded, key) != next_value);
        if !edited && next_value.as_ref() != Some(&current_value) {
            kept.push((key, escape_property_value(&current_value)));
        }
    }
    if kept.is_empty() {
        return next;
    }
    String::from_utf8_lossy(&apply_updates(next.as_bytes(), &kept)).into_owned()
}

/// Ensures RCON is enabled with a port + password, reusing any existing valid
/// values and only writing when something is missing/incorrect. Returns the
/// effective config. The file is created if it does not exist yet (the server
/// fills in the remaining defaults on first launch).
pub(in crate::app) fn ensure_rcon_enabled(directory: &Path) -> Result<RconConfig, String> {
    let existing_port = read_untrimmed_property(directory, "rcon.port")
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|port| *port > 0);
    let existing_password =
        read_untrimmed_property(directory, "rcon.password").filter(|value| !value.is_empty());
    let enabled = read_untrimmed_property(directory, "enable-rcon")
        .is_some_and(|value| value.eq_ignore_ascii_case("true"));
    let broadcast_silenced = read_untrimmed_property(directory, "broadcast-rcon-to-ops")
        .is_some_and(|value| value.eq_ignore_ascii_case("false"));

    let port = existing_port.unwrap_or_else(free_loopback_port);
    let password = existing_password.clone().unwrap_or_else(generate_password);

    let needs_write =
        !enabled || existing_port.is_none() || existing_password.is_none() || !broadcast_silenced;

    if needs_write {
        let updates = [
            ("enable-rcon", "true".to_string()),
            ("rcon.port", port.to_string()),
            ("rcon.password", escape_property_value(&password)),
            ("broadcast-rcon-to-ops", "false".to_string()),
        ];
        apply_properties(directory, &updates)?;
    }

    Ok(RconConfig { port, password })
}

/// Sets each `(key, value)` in `server.properties`, in every entry of a repeated
/// key, and appends missing keys. Values are given in `.properties` form
/// (`\u00A7`, `\\`).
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
    replace_file(&path, &updated).map_err(|err| file_write_error(PROPERTIES_FILE_NAME, &err))
}

fn apply_updates(existing: &[u8], updates: &[(&str, String)]) -> Vec<u8> {
    let newline: &[u8] = if existing.windows(2).any(|pair| pair == b"\r\n") {
        b"\r\n"
    } else {
        b"\n"
    };
    let (bom, lines) = split_bom(existing);
    let mut out = Vec::with_capacity(existing.len() + 128);
    out.extend_from_slice(bom);
    let mut written: HashSet<&str> = HashSet::new();
    let mut last_line_continues = false;

    for line in logical_lines(lines) {
        let update = line
            .entry()
            .and_then(|(key, _)| updates.iter().find(|(update_key, _)| *update_key == key));
        if let Some((key, value)) = update {
            out.extend_from_slice(property_line(key, value).as_bytes());
            out.extend_from_slice(line.ending);
            written.insert(key);
            last_line_continues = false;
        } else {
            out.extend_from_slice(line.full);
            let content = line.full.strip_suffix(line.ending).unwrap_or(line.full);
            last_line_continues = !line.text.is_empty() && continues_on_next_line(content);
        }
    }

    for (key, value) in updates {
        if !written.insert(key) {
            continue;
        }
        if !out.is_empty() && !out.ends_with(b"\n") {
            out.extend_from_slice(newline);
        }
        // A blank line ends a value the file leaves continued, so it can't
        // swallow the new entry.
        if std::mem::take(&mut last_line_continues) {
            out.extend_from_slice(newline);
        }
        out.extend_from_slice(property_line(key, value).as_bytes());
        out.extend_from_slice(newline);
    }
    out
}

/// `key=value` as one plain-ASCII line. Backslashes are left alone (the value
/// is already in `.properties` form), except that a lone one at the end is
/// doubled so it can't continue the value on the next line. A raw line break,
/// which would otherwise start a new property, and anything outside printable
/// ASCII, whose bytes would depend on the file's encoding, become escapes.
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
    if continues_on_next_line(line.as_bytes()) {
        line.push('\\');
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
fn unescape_property_value(raw: &str) -> String {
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
    if read_untrimmed_property(directory, "motd").is_some() {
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

    #[test]
    fn an_update_never_writes_into_the_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = properties_path(dir.path());
        fs::write(&path, "server-port=25570\n").unwrap();
        // A second name for the same file shows what happens to its contents: an
        // in-place write, which a crash can cut off, would change it too.
        let original = dir.path().join("original");
        fs::hard_link(&path, &original).unwrap();

        set_server_port(dir.path(), 25571).unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), "server-port=25571\n");
        assert_eq!(
            fs::read_to_string(&original).unwrap(),
            "server-port=25570\n"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_file_held_open_by_another_program_is_reported_as_in_use_and_left_unchanged() {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_SHARE_READ_WRITE: u32 = 0x1 | 0x2;
        let dir = tempfile::tempdir().unwrap();
        let path = properties_path(dir.path());
        fs::write(&path, "server-port=25570\n").unwrap();
        let holder = fs::File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ_WRITE)
            .open(&path)
            .unwrap();

        let err = set_server_port(dir.path(), 25571).unwrap_err();

        assert!(
            err.starts_with("server.properties is in use by another program"),
            "{err}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "server-port=25570\n");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

        drop(holder);
        set_server_port(dir.path(), 25571).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "server-port=25571\n");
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

    /// What `read_property` returns for `key` in a server.properties with `content`.
    fn read_from(content: &[u8], key: &str) -> Option<String> {
        let dir = tempfile::tempdir().unwrap();
        fs::write(properties_path(dir.path()), content).unwrap();
        read_property(dir.path(), key)
    }

    // The expected values in the parsing tests below are what a real
    // `java.util.Properties` returns for the same text, except that mserve
    // ignores whitespace around a value.

    #[test]
    fn the_last_value_of_a_repeated_key_wins() {
        let content = b"server-port=25565\nmotd=x\nserver-port=25570\n";
        assert_eq!(read_from(content, "server-port").unwrap(), "25570");
        // Also when the last one is empty: the server sees an empty value.
        assert_eq!(read_from(b"motd=x\nmotd=\n", "motd"), None);
    }

    #[test]
    fn keys_are_case_sensitive() {
        assert_eq!(read_from(b"Server-Port=1\n", "server-port"), None);
        assert_eq!(
            apply_to(b"Server-Port=1\n", &[("server-port", "2")]),
            b"Server-Port=1\nserver-port=2\n"
        );
    }

    #[test]
    fn whitespace_around_a_value_is_ignored_on_read() {
        for content in [
            &b"level-name = world \t\r\n"[..],
            b"level-name=\\ world\\ \n",
        ] {
            assert_eq!(read_from(content, "level-name").unwrap(), "world");
        }
    }

    #[test]
    fn a_deliberately_blank_motd_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = properties_path(dir.path());
        fs::write(&path, "motd=\\ \n").unwrap();
        assert!(!ensure_default_motd(dir.path(), "Survival").unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), "motd=\\ \n");
    }

    #[test]
    fn a_continued_line_is_one_entry() {
        for content in [
            &b"level-name=my\\\n  world\nmotd=x\n"[..],
            b"level-name=my\\\r\n\tworld\r\n",
            b"level-\\\n  name=myworld\n",
            // A comment or a blank line doesn't continue, an escaped backslash neither.
            b"# note \\\nlevel-name=myworld\n",
            b"\\\nlevel-name=myworld\n",
            b"motd=x\\\\\nlevel-name=myworld\n",
            // Nothing left to continue with.
            b"level-name=myworld\\",
            b"level-name=myworld\\\n\n",
        ] {
            assert_eq!(
                read_from(content, "level-name").as_deref(),
                Some("myworld"),
                "{}",
                String::from_utf8_lossy(content)
            );
        }
        // The continuation isn't an entry of its own.
        assert_eq!(
            read_from(b"motd=x \\\nserver-port=7\n", "server-port"),
            None
        );
    }

    #[test]
    fn a_lone_carriage_return_ends_a_line() {
        let content = b"motd=x\rserver-port=1\rpvp=true\r";
        assert_eq!(read_from(content, "server-port").unwrap(), "1");
        assert_eq!(
            apply_to(content, &[("server-port", "2")]),
            b"motd=x\rserver-port=2\rpvp=true\r"
        );
    }

    #[test]
    fn escapes_in_keys_and_values_are_decoded() {
        assert_eq!(
            read_from(b"server-ip=\\:\\:1\n", "server-ip").unwrap(),
            "::1"
        );
        assert_eq!(read_from(b"server\\-port=1\n", "server-port").unwrap(), "1");
        assert_eq!(read_from(b"a\\=b=1\n", "a=b").unwrap(), "1");
        assert_eq!(
            apply_to(b"server\\-port=1\n", &[("server-port", "2")]),
            b"server-port=2\n"
        );
    }

    #[test]
    fn a_written_value_is_the_one_read_back() {
        for content in [
            &b"server-port=1\nmotd=x\nserver-port=3\n"[..],
            b"server-port=\\\n  1\nserver-port=3\\\n4\n",
            b"server-\\\nport=1\n",
            // Without a guard the new line would continue the last value.
            b"motd=x\\",
            b"motd=x\\\n",
            b"motd=x\\\r\n",
            b"# note\\",
            b"",
        ] {
            let written = apply_to(content, &[("server-port", "2")]);
            let shown = String::from_utf8_lossy(&written).into_owned();
            assert_eq!(
                read_from(&written, "server-port").as_deref(),
                Some("2"),
                "{shown}"
            );
            assert_eq!(read_from(&written, "motd"), read_from(content, "motd"));
            // Setting the same value again changes nothing.
            assert_eq!(apply_to(&written, &[("server-port", "2")]), written);
        }
    }

    #[test]
    fn a_value_ending_in_a_backslash_does_not_swallow_the_next_key() {
        let written = apply_to(b"motd=x\nserver-port=1\n", &[("motd", r"hi\")]);
        assert_eq!(written, b"motd=hi\\\\\nserver-port=1\n");
    }

    #[test]
    fn a_later_enable_rcon_false_is_fixed_on_start() {
        let dir = tempfile::tempdir().unwrap();
        let path = properties_path(dir.path());
        fs::write(
            &path,
            "enable-rcon=true\nrcon.port=40000\nrcon.password=old\nbroadcast-rcon-to-ops=false\n\
             enable-rcon=false\nrcon.port=40005\nrcon.password=new\n",
        )
        .unwrap();
        assert!(read_rcon_config(dir.path()).is_none());

        let config = ensure_rcon_enabled(dir.path()).unwrap();
        assert_eq!((config.port, config.password.as_str()), (40005, "new"));
        assert_eq!(
            read_property(dir.path(), "enable-rcon").as_deref(),
            Some("true")
        );
        assert!(
            !fs::read_to_string(&path)
                .unwrap()
                .contains("enable-rcon=false")
        );
    }

    #[test]
    fn rcon_values_the_server_rejects_for_a_trailing_space_are_rewritten() {
        // Minecraft doesn't trim: `true ` is not true and `25580 ` is no number.
        let dir = tempfile::tempdir().unwrap();
        let path = properties_path(dir.path());
        fs::write(
            &path,
            "enable-rcon=true \nrcon.port=25580 \nrcon.password=pw \nbroadcast-rcon-to-ops=false\n",
        )
        .unwrap();
        assert!(read_rcon_config(dir.path()).is_none());
        let config = ensure_rcon_enabled(dir.path()).unwrap();
        // The space is part of the password the server checks.
        assert_eq!(config.password, "pw ");
        let written = fs::read_to_string(&path).unwrap();
        assert!(written.starts_with(&format!(
            "enable-rcon=true\nrcon.port={}\nrcon.password=pw \n",
            config.port
        )));
    }

    #[test]
    fn an_rcon_password_with_escapes_is_the_one_the_server_uses() {
        // Minecraft rewrites the file on start and escapes `!`, `:`, `=` and `\`.
        let dir = tempfile::tempdir().unwrap();
        let path = properties_path(dir.path());
        fs::write(
            &path,
            "enable-rcon=false\nrcon.port=25580\nrcon.password=a\\!b\\\\c\n",
        )
        .unwrap();
        assert_eq!(ensure_rcon_enabled(dir.path()).unwrap().password, r"a!b\c");
        assert_eq!(read_rcon_config(dir.path()).unwrap().password, r"a!b\c");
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
