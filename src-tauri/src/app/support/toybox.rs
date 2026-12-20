//! The `.mserve-toybox.json` sidecar next to `mserve.json`: the server's
//! Toybox data: which actions are pinned to the Overview (`pins`, here), and
//! the recurring announcements, countdown timers and schedules the Toybox
//! scheduler runs (`announcements`, `timers`, `schedules`, in `schedules.rs`),
//! and the user's custom buttons (`custom_buttons`, in `custom_buttons.rs`).
//!
//! The file is versioned (`version`) and every key this build doesn't know is
//! kept when the file is rewritten, so an older mserve never drops what a newer
//! one stored. Keys on disk are `snake_case`, like the other sidecars; the IPC
//! structs below are camelCase.
//!
//! `pins` is absent until the user pins or unpins something: the frontend then
//! uses its default pins, so new defaults reach servers that never changed them.

mod custom_buttons;
mod schedules;

pub(in crate::app) use custom_buttons::*;
pub(in crate::app) use schedules::*;

use super::core::replace_file;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const TOYBOX_FILE: &str = ".mserve-toybox.json";
/// Where an unreadable sidecar is kept before a save writes a fresh one.
const TOYBOX_BACKUP_FILE: &str = ".mserve-toybox.json.bak";

/// The schema this build writes. Bump it when a key changes meaning (adding a
/// key doesn't need a bump: unknown keys are kept either way).
pub(in crate::app) const TOYBOX_SCHEMA_VERSION: u32 = 1;

/// The most pins a server keeps; well above the number of actions.
const MAX_PINS: usize = 256;
const MAX_ACTION_ID_LEN: usize = 64;

/// Serializes read-modify-writes of the sidecar.
static TOYBOX_LOCK: Mutex<()> = Mutex::new(());

/// The file as stored. `other` holds every key this build doesn't know.
#[derive(Debug, Default, Serialize, Deserialize)]
struct ToyboxFile {
    #[serde(default)]
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pins: Option<Vec<String>>,
    /// Kept as raw entries: `schedules.rs` reads each one, so an entry a newer
    /// mserve wrote (a new action type) is skipped and kept, not the whole file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    announcements: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    timers: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    schedules: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    custom_buttons: Option<Vec<Value>>,
    #[serde(flatten)]
    other: Map<String, Value>,
}

/// The Toybox data the frontend reads (`get_server_toybox`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct ServerToybox {
    /// Pinned action ids, or `None` when the user never changed the pins (use
    /// the defaults).
    pub pins: Option<Vec<String>>,
}

/// A change to the Toybox data (`set_server_toybox`): each field that is set
/// replaces the stored value, the others are kept.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct ServerToyboxPatch {
    #[serde(default)]
    pub pins: Option<Vec<String>>,
}

fn sidecar_path(directory: &Path) -> PathBuf {
    directory.join(TOYBOX_FILE)
}

/// Why the stored file couldn't be used.
enum ReadError {
    /// The file couldn't be read (in use, no permission): try again later, never replace it.
    Io(std::io::Error),
    /// The file was read but isn't a Toybox file.
    Corrupt,
}

/// The stored file, or `Ok(None)` when there is none.
fn read_file(directory: &Path) -> Result<Option<ToyboxFile>, ReadError> {
    let text = match fs::read_to_string(sidecar_path(directory)) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(ReadError::Io(err)),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|_| ReadError::Corrupt)
}

fn to_view(file: &ToyboxFile) -> ServerToybox {
    ServerToybox {
        pins: file.pins.clone(),
    }
}

/// The server's Toybox data. A missing sidecar, or one that isn't valid JSON
/// (set aside on the next save), reads as the defaults. A sidecar that can't
/// be read at all (in use, no permission) is an error: reading it as the
/// defaults would let the next save overwrite the stored pins.
pub(in crate::app) fn read_server_toybox(directory: &Path) -> Result<ServerToybox, String> {
    match read_file(directory) {
        Ok(file) => Ok(file.as_ref().map(to_view).unwrap_or_default()),
        Err(ReadError::Corrupt) => Ok(ServerToybox::default()),
        Err(ReadError::Io(err)) => Err(format!("Could not read {TOYBOX_FILE}. {err}")),
    }
}

fn is_valid_action_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ACTION_ID_LEN
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
}

/// Trims, checks and de-duplicates pin ids, keeping their order.
fn normalize_pins(pins: Vec<String>) -> Result<Vec<String>, String> {
    if pins.len() > MAX_PINS {
        return Err("Too many pinned Toybox actions.".to_string());
    }
    let mut seen = HashSet::new();
    let mut normalized = Vec::with_capacity(pins.len());
    for pin in pins {
        let id = pin.trim();
        if !is_valid_action_id(id) {
            return Err(format!("\"{id}\" is not a Toybox action."));
        }
        if seen.insert(id.to_string()) {
            normalized.push(id.to_string());
        }
    }
    Ok(normalized)
}

/// Applies `patch` to the sidecar and returns the result. Keys the patch
/// doesn't set, and keys this build doesn't know, are kept. A sidecar that
/// isn't valid JSON is moved to `.mserve-toybox.json.bak` first, so nothing in
/// it is lost; one that can't be read at all is left alone and the save fails.
pub(in crate::app) fn update_server_toybox(
    directory: &Path,
    patch: ServerToyboxPatch,
) -> Result<ServerToybox, String> {
    let pins = patch.pins.map(normalize_pins).transpose()?;
    let file = edit_toybox_file(directory, |file| {
        if let Some(pins) = pins {
            file.pins = Some(pins);
        }
    })?;
    Ok(to_view(&file))
}

/// Reads the sidecar, applies `edit` and writes it back, under the lock. A
/// sidecar that isn't valid JSON is set aside first; one that can't be read is
/// left alone and the save fails.
fn edit_toybox_file(
    directory: &Path,
    edit: impl FnOnce(&mut ToyboxFile),
) -> Result<ToyboxFile, String> {
    let _guard = TOYBOX_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut file = match read_file(directory) {
        Ok(file) => file.unwrap_or_default(),
        Err(ReadError::Io(err)) => return Err(format!("Could not read {TOYBOX_FILE}. {err}")),
        Err(ReadError::Corrupt) => {
            fs::rename(sidecar_path(directory), directory.join(TOYBOX_BACKUP_FILE)).map_err(
                |err| format!("Could not set aside the unreadable {TOYBOX_FILE}. {err}"),
            )?;
            ToyboxFile::default()
        }
    };

    edit(&mut file);
    // Never lower the version a newer mserve wrote.
    file.version = file.version.max(TOYBOX_SCHEMA_VERSION);

    let bytes = serde_json::to_vec_pretty(&file).map_err(|err| err.to_string())?;
    replace_file(&sidecar_path(directory), &bytes)
        .map_err(|err| format!("Could not save {TOYBOX_FILE}. {err}"))?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn pins(ids: &[&str]) -> Option<Vec<String>> {
        Some(ids.iter().map(|id| id.to_string()).collect())
    }

    fn stored(directory: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(sidecar_path(directory)).unwrap()).unwrap()
    }

    #[test]
    fn a_missing_sidecar_reads_as_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            read_server_toybox(dir.path()),
            Ok(ServerToybox { pins: None })
        );
    }

    #[test]
    fn pins_round_trip_with_the_schema_version() {
        let dir = tempfile::tempdir().unwrap();
        let saved = update_server_toybox(
            dir.path(),
            ServerToyboxPatch {
                pins: pins(&["time-day", "kick"]),
            },
        )
        .unwrap();
        assert_eq!(saved.pins, pins(&["time-day", "kick"]));
        assert_eq!(read_server_toybox(dir.path()), Ok(saved));
        assert_eq!(
            stored(dir.path()),
            json!({ "version": TOYBOX_SCHEMA_VERSION, "pins": ["time-day", "kick"] })
        );
    }

    #[test]
    fn an_empty_pin_list_is_kept_apart_from_no_pins() {
        let dir = tempfile::tempdir().unwrap();
        update_server_toybox(dir.path(), ServerToyboxPatch { pins: pins(&[]) }).unwrap();
        assert_eq!(
            read_server_toybox(dir.path()).unwrap().pins,
            Some(Vec::new())
        );
    }

    #[test]
    fn keys_from_a_newer_mserve_survive_a_rewrite() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            sidecar_path(dir.path()),
            r#"{"version":7,"pins":["a"],"timers":[{"name":"Restart","minutes":5}]}"#,
        )
        .unwrap();

        update_server_toybox(dir.path(), ServerToyboxPatch { pins: pins(&["b"]) }).unwrap();

        assert_eq!(
            stored(dir.path()),
            json!({ "version": 7, "pins": ["b"], "timers": [{ "name": "Restart", "minutes": 5 }] })
        );
    }

    #[test]
    fn a_patch_without_pins_keeps_them() {
        let dir = tempfile::tempdir().unwrap();
        update_server_toybox(dir.path(), ServerToyboxPatch { pins: pins(&["a"]) }).unwrap();
        let saved = update_server_toybox(dir.path(), ServerToyboxPatch::default()).unwrap();
        assert_eq!(saved.pins, pins(&["a"]));
    }

    #[test]
    fn pins_are_trimmed_and_deduplicated_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let saved = update_server_toybox(
            dir.path(),
            ServerToyboxPatch {
                pins: pins(&[" kick ", "ban", "kick", "custom:3f2a"]),
            },
        )
        .unwrap();
        assert_eq!(saved.pins, pins(&["kick", "ban", "custom:3f2a"]));
    }

    #[test]
    fn a_bad_pin_id_is_refused_and_nothing_is_written() {
        let dir = tempfile::tempdir().unwrap();
        for bad in ["", "two words", "a\nb", &"x".repeat(65)] {
            assert!(
                update_server_toybox(dir.path(), ServerToyboxPatch { pins: pins(&[bad]) }).is_err()
            );
        }
        assert!(!sidecar_path(dir.path()).exists());
    }

    #[test]
    fn an_unreadable_sidecar_reads_as_defaults_and_is_kept_aside_on_save() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(sidecar_path(dir.path()), "{ not json").unwrap();
        assert_eq!(read_server_toybox(dir.path()), Ok(ServerToybox::default()));

        update_server_toybox(dir.path(), ServerToyboxPatch { pins: pins(&["a"]) }).unwrap();

        assert_eq!(read_server_toybox(dir.path()).unwrap().pins, pins(&["a"]));
        assert_eq!(
            fs::read_to_string(dir.path().join(TOYBOX_BACKUP_FILE)).unwrap(),
            "{ not json"
        );
    }

    #[test]
    fn a_sidecar_that_cannot_be_read_is_an_error_and_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        // A directory where the file should be: reading it fails on every OS.
        fs::create_dir(sidecar_path(dir.path())).unwrap();

        assert!(read_server_toybox(dir.path()).is_err());
        assert!(
            update_server_toybox(dir.path(), ServerToyboxPatch { pins: pins(&["a"]) }).is_err()
        );
        assert!(sidecar_path(dir.path()).is_dir());
        assert!(!dir.path().join(TOYBOX_BACKUP_FILE).exists());
    }
}
