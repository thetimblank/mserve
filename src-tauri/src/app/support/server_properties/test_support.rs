//! File fixtures the server.properties tests share.

use super::*;
use std::fs;
use std::path::{Path, PathBuf};

/// `\u` followed by `hex`, spelled out so the expectation stays readable.
pub(super) fn unicode_escape(hex: &str) -> String {
    format!(r"\u{hex}")
}

/// What Notepad writes for "Unicode": UTF-16LE with a byte order mark.
pub(super) fn utf16_le_with_bom(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes
}

/// A `server.properties` saved as ISO-8859-1 (0xE9 = e-acute, 0xA7 = the
/// section sign of a color code), which is not valid UTF-8. Returns the
/// path and the exact bytes written.
pub(super) fn write_latin1_properties(dir: &Path) -> (PathBuf, Vec<u8>) {
    let path = dir.join("server.properties");
    let latin1 = b"#Minecraft server properties\nlevel-name=Caf\xe9\nmotd=\xa7aWelcome\nonline-mode=true\nwhite-list=true\nserver-port=25570\n".to_vec();
    fs::write(&path, &latin1).unwrap();
    (path, latin1)
}

/// Writes `content` as server.properties, applies `updates` and returns the file's bytes.
pub(super) fn apply_to(content: &[u8], updates: &[(&str, &str)]) -> Vec<u8> {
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

/// What `read_property` returns for `key` in a server.properties with `content`.
pub(super) fn read_from(content: &[u8], key: &str) -> Option<String> {
    let dir = tempfile::tempdir().unwrap();
    fs::write(properties_path(dir.path()), content).unwrap();
    read_property(dir.path(), key)
}
