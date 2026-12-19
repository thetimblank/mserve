//! The .properties format: entries, line continuations and escapes.

use super::encoding::split_bom;

/// `ch` as Java `.properties` `\uXXXX` escapes (a surrogate pair outside the BMP).
pub(super) fn java_unicode_escape(ch: char) -> String {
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
pub(super) fn continues_on_next_line(line: &[u8]) -> bool {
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
pub(super) struct LogicalLine<'a> {
    /// The exact bytes of all its physical lines, including their endings.
    pub(super) full: &'a [u8],
    /// The ending of its last physical line (empty at the end of the file).
    pub(super) ending: &'a [u8],
    /// The entry's text with its continuation lines joined, still escaped.
    /// Empty for a comment or a blank line.
    pub(super) text: Vec<u8>,
}

impl LogicalLine<'_> {
    /// The decoded key and value, when this line is a property entry.
    pub(super) fn entry(&self) -> Option<(String, String)> {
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
pub(super) fn logical_lines(bytes: &[u8]) -> impl Iterator<Item = LogicalLine<'_>> {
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

/// The value (possibly empty) the server reads for `key` from
/// `server.properties` text: keys are case-sensitive, the last entry of a
/// repeated key wins, escapes are decoded and trailing whitespace is kept.
pub(in crate::app) fn property_value(text: &str, key: &str) -> Option<String> {
    logical_lines(split_bom(text.as_bytes()).1)
        .filter_map(|line| line.entry())
        .filter(|(found_key, _)| found_key == key)
        .last()
        .map(|(_, value)| value)
}

/// `key=value` as one plain-ASCII line. Backslashes are left alone (the value
/// is already in `.properties` form), except that a lone one at the end is
/// doubled so it can't continue the value on the next line. A raw line break,
/// which would otherwise start a new property, and anything outside printable
/// ASCII, whose bytes would depend on the file's encoding, become escapes.
pub(super) fn property_line(key: &str, value: &str) -> String {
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

/// Escapes a value for a `.properties` file the way Java's `Properties.store`
/// does, so the server reads back exactly `value`: backslashes and control
/// characters are escaped, a leading space survives as `\ `, and anything outside
/// printable ASCII becomes a `\uXXXX` escape (the server may read the file as
/// ISO-8859-1). This matches the MOTD editor, which stores `§` as `\u00A7`.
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

#[cfg(test)]
mod tests {
    use super::super::test_support::{apply_to, read_from, unicode_escape};
    use super::*;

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
}
