//! Reading and (idempotently) updating `server.properties`.
//!
//! The app owns the server files, so the most reliable way to get a universal
//! command/telemetry channel is to provision RCON ourselves: ensure
//! `enable-rcon=true`, a free `rcon.port`, and a strong random `rcon.password`.
//! The server binds RCON like its game port (`server-ip`, or all interfaces), so
//! the password is the only thing protecting it on the LAN.
//!
//! A user can turn this off per server (mserve.json `rcon_enabled: false`, see
//! `is_rcon_managed`): mserve then turns RCON off once, never provisions or
//! connects to it, and leaves the RCON keys to the user.

mod encoding;
mod entries;
mod rcon_keys;
#[cfg(test)]
mod test_support;

use super::core::replace_file;
use super::file_errors::{file_read_error, file_write_error};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub(in crate::app) use encoding::*;
pub(in crate::app) use entries::*;
pub(in crate::app) use rcon_keys::*;

const PROPERTIES_FILE_NAME: &str = "server.properties";

fn properties_path(directory: &Path) -> PathBuf {
    directory.join(PROPERTIES_FILE_NAME)
}

/// Reads a single non-empty property value from `server.properties`, without
/// the whitespace around it. Minecraft does keep that whitespace (`25570 ` is no
/// number to it), but mserve deliberately tolerates it. During a run behind the
/// seamless-wake relay this is the user's value, not the loopback address and
/// internal port mserve wrote for the run.
pub(in crate::app) fn read_property(directory: &Path, key: &str) -> Option<String> {
    let bytes = fs::read(properties_path(directory)).ok()?;
    let (text, _) = decode_properties(&bytes).ok()?;
    let text = super::user_view_of_properties(directory, &text);
    let value = property_value(&text, key)?;
    Some(value.trim().to_string()).filter(|value| !value.is_empty())
}

/// Like [`read_property`], but exactly the value the server sees. For the keys
/// mserve itself sets, where it has to notice a value the server would reject.
fn read_untrimmed_property(directory: &Path, key: &str) -> Option<String> {
    read_raw_property(directory, key).filter(|value| !value.is_empty())
}

/// The value the server reads for `key`, even an empty one, or `None` when the
/// file or the key is missing (the server then uses its default).
pub(in crate::app) fn read_raw_property(directory: &Path, key: &str) -> Option<String> {
    let bytes = fs::read(properties_path(directory)).ok()?;
    let (text, _) = decode_properties(&bytes).ok()?;
    property_value(&text, key)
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

/// `text` (decoded `server.properties` content) with each `(key, value)` set
/// the way [`apply_properties`] sets it in the file. Values are in `.properties` form.
pub(in crate::app) fn with_properties(text: &str, updates: &[(&str, String)]) -> String {
    if updates.is_empty() {
        return text.to_string();
    }
    String::from_utf8_lossy(&apply_updates(text.as_bytes(), updates)).into_owned()
}

/// Every key of decoded `server.properties` content with the value the server
/// reads for it (the last entry of a repeated key), in file order.
pub(in crate::app) fn property_entries(text: &str) -> Vec<(String, String)> {
    let mut entries: Vec<(String, String)> = Vec::new();
    for (key, value) in logical_lines(split_bom(text.as_bytes()).1).filter_map(|line| line.entry())
    {
        match entries.iter_mut().find(|(found, _)| *found == key) {
            Some(entry) => entry.1 = value,
            None => entries.push((key, value)),
        }
    }
    entries
}

/// Updates (or appends) the `server-port` key in `server.properties`.
pub(in crate::app) fn set_server_port(directory: &Path, port: u16) -> Result<(), String> {
    let updates = [("server-port", port.to_string())];
    apply_properties(directory, &updates)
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
    use super::test_support::{
        apply_to, unicode_escape, utf16_le_with_bom, write_latin1_properties,
    };
    use super::*;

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
    fn a_deliberately_blank_motd_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = properties_path(dir.path());
        fs::write(&path, "motd=\\ \n").unwrap();
        assert!(!ensure_default_motd(dir.path(), "Survival").unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), "motd=\\ \n");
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
