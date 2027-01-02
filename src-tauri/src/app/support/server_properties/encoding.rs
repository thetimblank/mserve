//! The bytes of a server.properties file: UTF-8 or Latin-1, with or without a BOM.

use super::PROPERTIES_FILE_NAME;
use super::entries::java_unicode_escape;
use crate::app::support::file_errors::file_read_error;
use std::path::Path;
use std::{fs, io};

const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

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
pub(super) fn is_utf16(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) || bytes.contains(&0)
}

pub(super) fn utf16_error() -> String {
    "server.properties is saved as \"Unicode\" (UTF-16) text, which Minecraft can't read, so the \
     server ignores its settings. mserve left it unchanged. Open it in a text editor and save it \
     again with the encoding set to UTF-8."
        .to_string()
}

/// Decodes `server.properties` the way Minecraft reads it: as UTF-8 when it is
/// valid, otherwise as ISO-8859-1. Every byte is an ISO-8859-1 character
/// (U+0000 to U+00FF), so the fallback is lossless and `encode_properties`
/// turns the text back into the same bytes. A UTF-8 byte order mark is left out:
/// it isn't part of the first key, and no write puts it back.
pub(in crate::app) fn decode_properties(
    bytes: &[u8],
) -> Result<(String, PropertiesEncoding), String> {
    if is_utf16(bytes) {
        return Err(utf16_error());
    }
    let bytes = without_bom(bytes);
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

/// `bytes` after a UTF-8 byte order mark, if there is one.
pub(super) fn without_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes)
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{unicode_escape, utf16_le_with_bom, write_latin1_properties};
    use super::*;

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
}
