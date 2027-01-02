//! Staged config files: the `files` part of `.mserve-pending.json`, keyed by
//! file name.
//!
//! - The player lists (ops.json, banned-players.json, banned-ips.json) are
//!   staged row by row (`kind: "rows"`), for the changes no console command
//!   covers (an op's level, a ban's expiry) and for a change the server couldn't
//!   be sent. A running server rewrites these files itself on every `/op` or
//!   `/ban`, so the rows are merged into the file at the next start, never
//!   written over it.
//! - Any other file is staged whole (`kind: "text"`) with the hash of the text
//!   the editor loaded. If the file no longer matches it when the staged text
//!   applies, the server changed it in the meantime: its version is kept as
//!   `<file>.bak` before the staged one is written. So is a staged version that
//!   another save replaces without having seen it (`config_files/disk_changes.rs`).
//!
//! ```json
//! "files": {
//!   "ops.json": { "kind": "rows", "rows": {
//!     "069a79f4-44e9-4726-a5be-fca90e38aaf5": {
//!       "change": "update", "uuid": "069a79f4-…", "name": "Notch", "values": { "level": 2 } } } },
//!   "bukkit.yml": { "kind": "text", "content": "settings: …", "baseHash": "9f86d0…" }
//! }
//! ```

use crate::app::support::{read_user_config_file, replace_file, replace_file_with};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

pub(in crate::app) const OPS_FILE: &str = "ops.json";
pub(in crate::app) const BANNED_PLAYERS_FILE: &str = "banned-players.json";
pub(in crate::app) const BANNED_IPS_FILE: &str = "banned-ips.json";
const WHITELIST_FILE: &str = "whitelist.json";

/// A JSON list the server keeps in memory and rewrites on its own commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum PlayerList {
    Ops,
    BannedPlayers,
    BannedIps,
    /// Saved live (the server reloads it), so its rows are never staged.
    Whitelist,
}

impl PlayerList {
    pub(in crate::app) fn from_file_name(file_name: &str) -> Option<Self> {
        match file_name {
            OPS_FILE => Some(Self::Ops),
            BANNED_PLAYERS_FILE => Some(Self::BannedPlayers),
            BANNED_IPS_FILE => Some(Self::BannedIps),
            WHITELIST_FILE => Some(Self::Whitelist),
            _ => None,
        }
    }

    pub(in crate::app) fn file_name(self) -> &'static str {
        match self {
            Self::Ops => OPS_FILE,
            Self::BannedPlayers => BANNED_PLAYERS_FILE,
            Self::BannedIps => BANNED_IPS_FILE,
            Self::Whitelist => WHITELIST_FILE,
        }
    }

    /// The keys in the order the server writes them.
    fn key_order(self) -> &'static [&'static str] {
        match self {
            Self::Ops => &["uuid", "name", "level", "bypassesPlayerLimit"],
            Self::BannedPlayers => &["uuid", "name", "created", "source", "expires", "reason"],
            Self::BannedIps => &["ip", "created", "source", "expires", "reason"],
            Self::Whitelist => &["uuid", "name"],
        }
    }

    /// The key a row is staged under: its IP for an IP ban, else its UUID, or
    /// `name:<name>` when it has none. Lowercase, as the server compares them.
    /// `None` for a row with nothing to identify it by.
    pub(in crate::app) fn row_key(self, row: &Map<String, Value>) -> Option<String> {
        let field = |key: &str| {
            row.get(key)
                .and_then(Value::as_str)
                .map(|value| value.trim().to_lowercase())
                .filter(|value| !value.is_empty())
        };
        if self == Self::BannedIps {
            return field("ip");
        }
        field("uuid").or_else(|| field("name").map(|name| format!("name:{name}")))
    }
}

/// What a staged row does to the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) enum RowChange {
    /// Adds the row (`values` is the whole row), or sets its values when the
    /// file already has it.
    Add,
    /// Sets `values` on the row, if the file still has it.
    Update,
    /// Removes the row.
    Remove,
}

/// One staged change to a player list row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct PendingRow {
    pub(in crate::app) change: RowChange,
    /// Which row: matched by UUID, then by name (players), or by IP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::app) uuid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::app) name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::app) ip: Option<String>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub(in crate::app) values: Map<String, Value>,
}

impl PendingRow {
    /// A change to the row `row` identifies, setting `values`.
    pub(in crate::app) fn new(
        change: RowChange,
        row: &Map<String, Value>,
        values: Map<String, Value>,
    ) -> Self {
        let field = |key: &str| {
            row.get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        };
        Self {
            change,
            uuid: field("uuid"),
            name: field("name"),
            ip: field("ip"),
            values,
        }
    }
}

/// A staged config file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(in crate::app) enum PendingFile {
    /// Row changes to a player list, by [`PlayerList::row_key`].
    Rows { rows: BTreeMap<String, PendingRow> },
    /// A whole edited file, and the hash of the text it was edited from.
    Text { content: String, base_hash: String },
}

impl PendingFile {
    /// One change per staged row, or one for a whole file.
    pub(in crate::app) fn count(&self) -> usize {
        match self {
            Self::Rows { rows } => rows.len(),
            Self::Text { .. } => 1,
        }
    }
}

/// The hash a whole staged file keeps of the text it was edited from.
pub(in crate::app) fn content_hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// The rows of a player list file (an empty file has none).
pub(in crate::app) fn parse_rows(text: &str) -> Result<Vec<Map<String, Value>>, String> {
    if text.trim().is_empty() {
        return Ok(vec![]);
    }
    let value: Value =
        serde_json::from_str(text).map_err(|err| format!("It is not valid JSON: {err}"))?;
    let Value::Array(entries) = value else {
        return Err("It is not a JSON list.".to_string());
    };
    entries
        .into_iter()
        .enumerate()
        .map(|(index, entry)| match entry {
            Value::Object(row) => Ok(row),
            _ => Err(format!("Entry {} is not an object.", index + 1)),
        })
        .collect()
}

/// The list as the server writes it: two-space indent, its own keys first in
/// its order, then any others.
pub(in crate::app) fn write_rows(list: PlayerList, rows: &[Map<String, Value>]) -> String {
    if rows.is_empty() {
        return "[]".to_string();
    }
    let order = list.key_order();
    let rows: Vec<String> = rows
        .iter()
        .map(|row| {
            let mut keys: Vec<&String> = row.keys().collect();
            keys.sort_by_key(|key| {
                order
                    .iter()
                    .position(|known| known == key)
                    .unwrap_or(order.len())
            });
            let fields: Vec<String> = keys
                .into_iter()
                .map(|key| {
                    let key_text = serde_json::to_string(key).unwrap_or_default();
                    let value_text = serde_json::to_string(&row[key]).unwrap_or_default();
                    format!("    {key_text}: {value_text}")
                })
                .collect();
            if fields.is_empty() {
                "  {}".to_string()
            } else {
                format!("  {{\n{}\n  }}", fields.join(",\n"))
            }
        })
        .collect();
    format!("[\n{}\n]", rows.join(",\n"))
}

fn same_text(row: &Map<String, Value>, key: &str, wanted: Option<&String>) -> bool {
    wanted.is_some_and(|wanted| {
        row.get(key)
            .and_then(Value::as_str)
            .is_some_and(|value| value.trim().eq_ignore_ascii_case(wanted.trim()))
    })
}

/// The row a staged change is for: by IP for an IP ban, else by UUID, falling
/// back to the name (a UUID that changed with the server's online mode).
pub(in crate::app) fn find_row(
    list: PlayerList,
    rows: &[Map<String, Value>],
    change: &PendingRow,
) -> Option<usize> {
    if list == PlayerList::BannedIps {
        return rows
            .iter()
            .position(|row| same_text(row, "ip", change.ip.as_ref()));
    }
    rows.iter()
        .position(|row| same_text(row, "uuid", change.uuid.as_ref()))
        .or_else(|| {
            rows.iter()
                .position(|row| same_text(row, "name", change.name.as_ref()))
        })
}

/// Merges the staged rows into the file's rows: each change touches only its
/// own row, so what the server changed in the others stays. An update or
/// removal of a row the file no longer has is dropped. Removals go first: a
/// player whose UUID was edited is removed and added under the same name, and
/// the removal would find the new row by it. Returns how many changes did
/// something.
pub(in crate::app) fn merge_rows(
    list: PlayerList,
    rows: &mut Vec<Map<String, Value>>,
    staged: &BTreeMap<String, PendingRow>,
) -> usize {
    let mut applied = 0;
    let (removals, others): (Vec<_>, Vec<_>) = staged
        .values()
        .partition(|change| change.change == RowChange::Remove);
    for change in removals.into_iter().chain(others) {
        let found = find_row(list, rows, change);
        match (change.change, found) {
            (RowChange::Remove, Some(index)) => {
                rows.remove(index);
            }
            (RowChange::Add | RowChange::Update, Some(index)) => {
                for (key, value) in &change.values {
                    rows[index].insert(key.clone(), value.clone());
                }
            }
            (RowChange::Add, None) => rows.push(change.values.clone()),
            (RowChange::Update | RowChange::Remove, None) => continue,
        }
        applied += 1;
    }
    applied
}

/// The list's text with the staged rows merged in, as the editor shows it.
pub(in crate::app) fn merged_list_text(
    list: PlayerList,
    text: &str,
    staged: &BTreeMap<String, PendingRow>,
) -> Result<String, String> {
    let mut rows = parse_rows(text)?;
    merge_rows(list, &mut rows, staged);
    Ok(write_rows(list, &rows))
}

/// What the file has for a staged row right now.
#[derive(Debug, Clone, Copy)]
pub(in crate::app) enum OnDisk<'a> {
    Row(&'a Map<String, Value>),
    Missing,
    /// The file can't be read: nothing is compared, the change is kept.
    Unknown,
}

/// Folds one change into the staged rows of a list. A change that leaves the
/// file as it is leaves the set.
pub(in crate::app) fn stage_row(
    rows: &mut BTreeMap<String, PendingRow>,
    key: String,
    change: PendingRow,
    on_disk: OnDisk<'_>,
) {
    let mut next = match (change.change, rows.remove(&key)) {
        // Nothing to remove: a staged add of it is simply dropped.
        (RowChange::Remove, _) if matches!(on_disk, OnDisk::Missing) => return,
        (RowChange::Remove | RowChange::Add, _) => change,
        (RowChange::Update, Some(mut staged)) if staged.change != RowChange::Remove => {
            staged.values.extend(change.values);
            staged
        }
        (RowChange::Update, _) => change,
    };
    if next.change == RowChange::Remove {
        rows.insert(key, next);
        return;
    }
    if let OnDisk::Row(row) = on_disk {
        // The file already has the row: only its changed values are left.
        next.change = RowChange::Update;
        next.values
            .retain(|field, value| row.get(field) != Some(value));
    }
    if next.values.is_empty() {
        return;
    }
    rows.insert(key, next);
}

/// A file name the sidecar may stage: a plain name in the server directory.
pub(in crate::app) fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':'])
        && Path::new(name).file_name().is_some_and(|file| file == name)
}

/// Files below the server directory's top level that may be staged: the paper
/// config a network writes its forwarding into. An exact list, so a sidecar
/// edited by hand can't make a start write anywhere else.
pub(in crate::app) const NESTED_STAGEABLE_FILES: [&str; 1] = ["config/paper-global.yml"];

/// A name the sidecar may stage and a start may write.
pub(in crate::app) fn is_stageable_file_name(name: &str) -> bool {
    is_plain_file_name(name) || NESTED_STAGEABLE_FILES.contains(&name)
}

/// Keeps `bytes`, a version of the file `name` that is about to be lost, as
/// `<name>.bak`. A version already kept there stays, as it may be the only copy
/// of a change, and this one becomes `<name>.2.bak` and so on. Returns its name.
pub(in crate::app) fn keep_as_backup(
    directory: &Path,
    name: &str,
    bytes: &[u8],
) -> io::Result<String> {
    let mut backup = format!("{name}.bak");
    let mut number = 2;
    while let Ok(kept) = fs::read(directory.join(&backup)) {
        if kept == bytes {
            return Ok(backup);
        }
        backup = format!("{name}.{number}.bak");
        number += 1;
    }
    let path = directory.join(&backup);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    // No more readable than the file itself, which can hold a secret.
    let permissions = fs::metadata(directory.join(name))
        .ok()
        .map(|file| file.permissions());
    replace_file_with(&path, permissions, |temp| temp.write_all(bytes))?;
    Ok(backup)
}

/// Applies one staged file. Returns how many changes applied, and a line for
/// the console when the server's own version was kept as `<file>.bak`.
pub(in crate::app) fn apply_pending_file(
    directory: &Path,
    name: &str,
    file: &PendingFile,
) -> Result<(usize, Option<String>), String> {
    let path = directory.join(name);
    let existing = match read_user_config_file(directory, name) {
        Ok(bytes) => Some(bytes),
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => return Err(format!("Could not read {name}: {err}")),
    };
    match file {
        PendingFile::Rows { rows } => {
            let list = PlayerList::from_file_name(name)
                .ok_or_else(|| format!("{name} is not a player list."))?;
            let text = match &existing {
                Some(bytes) => String::from_utf8(bytes.clone())
                    .map_err(|_| format!("{name} is not UTF-8 text."))?,
                None => String::new(),
            };
            let mut current = parse_rows(&text)?;
            let applied = merge_rows(list, &mut current, rows);
            replace_file(&path, write_rows(list, &current).as_bytes())
                .map_err(|err| format!("Could not write {name}: {err}"))?;
            Ok((applied, None))
        }
        PendingFile::Text { content, base_hash } => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|err| format!("Could not create the folder for {name}: {err}"))?;
            }
            let mut note = None;
            if let Some(bytes) = existing.filter(|bytes| content_hash(bytes) != *base_hash) {
                let backup = keep_as_backup(directory, name, &bytes).map_err(|err| {
                    format!("Could not keep the server's version as {name}.bak: {err}")
                })?;
                note = Some(format!(
                    "The server changed {name} after your edit was staged, so its version was kept as {backup}. Your edit was applied."
                ));
            }
            replace_file(&path, content.as_bytes())
                .map_err(|err| format!("Could not write {name}: {err}"))?;
            Ok((1, note))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    const NOTCH: &str = "069a79f4-44e9-4726-a5be-fca90e38aaf5";
    const JEB: &str = "853c80ef-3c37-49fd-aa49-938b674adae6";

    #[test]
    fn rows_are_keyed_by_uuid_then_name_or_by_ip() {
        let op = row(json!({ "uuid": NOTCH.to_uppercase(), "name": "Notch" }));
        assert_eq!(PlayerList::Ops.row_key(&op), Some(NOTCH.to_string()));
        let named = row(json!({ "uuid": " ", "name": "Notch" }));
        assert_eq!(
            PlayerList::Ops.row_key(&named),
            Some("name:notch".to_string())
        );
        let ip = row(json!({ "ip": "10.0.0.1", "name": "x" }));
        assert_eq!(
            PlayerList::BannedIps.row_key(&ip),
            Some("10.0.0.1".to_string())
        );
        assert_eq!(PlayerList::BannedIps.row_key(&row(json!({}))), None);
    }

    #[test]
    fn a_merge_keeps_what_the_server_wrote_to_the_other_rows() {
        // The server opped Jeb itself after the stage, and rewrote the file.
        let disk = format!(
            r#"[{{"uuid":"{NOTCH}","name":"Notch","level":4,"bypassesPlayerLimit":false}},
               {{"uuid":"{JEB}","name":"jeb_","level":4,"bypassesPlayerLimit":false}}]"#
        );
        let mut staged = BTreeMap::new();
        let notch = row(json!({ "uuid": NOTCH, "name": "Notch" }));
        stage_row(
            &mut staged,
            NOTCH.to_string(),
            PendingRow::new(RowChange::Update, &notch, row(json!({ "level": 2 }))),
            OnDisk::Missing,
        );
        // Added while the server couldn't be reached.
        let alex = row(
            json!({ "uuid": "ec561538-f3fd-461d-aff5-086b22154bce", "name": "Alex", "level": 4, "bypassesPlayerLimit": true }),
        );
        stage_row(
            &mut staged,
            "ec561538-f3fd-461d-aff5-086b22154bce".to_string(),
            PendingRow::new(RowChange::Add, &alex, alex.clone()),
            OnDisk::Missing,
        );

        let merged =
            parse_rows(&merged_list_text(PlayerList::Ops, &disk, &staged).unwrap()).unwrap();

        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0]["level"], json!(2));
        assert_eq!(
            merged[1],
            row(json!({ "uuid": JEB, "name": "jeb_", "level": 4, "bypassesPlayerLimit": false }))
        );
        assert_eq!(merged[2], alex);
    }

    #[test]
    fn a_merge_falls_back_to_the_name_and_drops_changes_to_rows_that_are_gone() {
        let disk = r#"[{"uuid":"00000000-0000-3000-8000-000000000000","name":"Notch","level":4}]"#;
        let mut staged = BTreeMap::new();
        // Staged with the online UUID, the file has the offline one.
        let notch = row(json!({ "uuid": NOTCH, "name": "notch" }));
        staged.insert(
            NOTCH.to_string(),
            PendingRow::new(RowChange::Update, &notch, row(json!({ "level": 1 }))),
        );
        // Deopped in game since: the level change has no row left to set.
        let jeb = row(json!({ "uuid": JEB, "name": "jeb_" }));
        staged.insert(
            JEB.to_string(),
            PendingRow::new(RowChange::Update, &jeb, row(json!({ "level": 3 }))),
        );

        let mut rows = parse_rows(disk).unwrap();
        assert_eq!(merge_rows(PlayerList::Ops, &mut rows, &staged), 1);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["level"], json!(1));
    }

    #[test]
    fn a_removal_drops_the_row_and_cancels_a_staged_add() {
        let disk = rows_of(json!([{ "ip": "10.0.0.1", "reason": "x" }]));
        let mut staged = BTreeMap::new();
        let banned = row(json!({ "ip": "10.0.0.1" }));
        stage_row(
            &mut staged,
            "10.0.0.1".to_string(),
            PendingRow::new(RowChange::Remove, &banned, Map::new()),
            OnDisk::Row(&disk[0]),
        );
        let mut rows = disk.clone();
        merge_rows(PlayerList::BannedIps, &mut rows, &staged);
        assert!(rows.is_empty());

        // An add staged, then removed again before any start: nothing left.
        let new_ban = row(json!({ "ip": "10.0.0.2", "reason": "y" }));
        stage_row(
            &mut staged,
            "10.0.0.2".to_string(),
            PendingRow::new(RowChange::Add, &new_ban, new_ban.clone()),
            OnDisk::Missing,
        );
        stage_row(
            &mut staged,
            "10.0.0.2".to_string(),
            PendingRow::new(RowChange::Remove, &new_ban, Map::new()),
            OnDisk::Missing,
        );
        assert_eq!(staged.keys().collect::<Vec<_>>(), ["10.0.0.1"]);
    }

    fn rows_of(value: Value) -> Vec<Map<String, Value>> {
        parse_rows(&value.to_string()).unwrap()
    }

    #[test]
    fn staging_the_files_own_value_again_leaves_the_set() {
        let disk = rows_of(json!([{ "uuid": NOTCH, "name": "Notch", "level": 4 }]));
        let notch = row(json!({ "uuid": NOTCH, "name": "Notch" }));
        let mut staged = BTreeMap::new();
        stage_row(
            &mut staged,
            NOTCH.to_string(),
            PendingRow::new(RowChange::Update, &notch, row(json!({ "level": 2 }))),
            OnDisk::Row(&disk[0]),
        );
        assert_eq!(staged[NOTCH].values, row(json!({ "level": 2 })));
        stage_row(
            &mut staged,
            NOTCH.to_string(),
            PendingRow::new(RowChange::Update, &notch, row(json!({ "level": 4 }))),
            OnDisk::Row(&disk[0]),
        );
        assert!(staged.is_empty());
    }

    #[test]
    fn a_removal_is_kept_when_the_file_cannot_be_read() {
        let banned = row(json!({ "ip": "10.0.0.1" }));
        let mut staged = BTreeMap::new();
        stage_row(
            &mut staged,
            "10.0.0.1".to_string(),
            PendingRow::new(RowChange::Remove, &banned, Map::new()),
            OnDisk::Unknown,
        );
        assert_eq!(staged["10.0.0.1"].change, RowChange::Remove);
    }

    #[test]
    fn the_list_is_written_in_the_servers_key_order() {
        let rows = rows_of(
            json!([{ "level": 4, "name": "Notch", "extra": true, "uuid": NOTCH, "bypassesPlayerLimit": false }]),
        );
        assert_eq!(
            write_rows(PlayerList::Ops, &rows),
            format!(
                "[\n  {{\n    \"uuid\": \"{NOTCH}\",\n    \"name\": \"Notch\",\n    \"level\": 4,\n    \"bypassesPlayerLimit\": false,\n    \"extra\": true\n  }}\n]"
            )
        );
        assert_eq!(write_rows(PlayerList::Ops, &[]), "[]");
    }

    #[test]
    fn a_staged_file_name_must_stay_in_the_server_directory() {
        assert!(is_plain_file_name("bukkit.yml"));
        for name in ["", ".", "..", "../x.yml", "a/b.yml", r"a\b.yml", "C:x.yml"] {
            assert!(!is_plain_file_name(name), "{name}");
        }
    }

    #[test]
    fn a_whole_file_the_server_changed_since_is_kept_as_a_backup() {
        let dir = tempfile::tempdir().unwrap();
        let staged = PendingFile::Text {
            content: "edited: true\n".to_string(),
            base_hash: content_hash(b"loaded: true\n"),
        };
        fs::write(dir.path().join("bukkit.yml"), "loaded: true\n").unwrap();
        assert_eq!(
            apply_pending_file(dir.path(), "bukkit.yml", &staged).unwrap(),
            (1, None)
        );
        assert!(!dir.path().join("bukkit.yml.bak").exists());

        fs::write(dir.path().join("bukkit.yml"), "rewritten: true\n").unwrap();
        let (applied, note) = apply_pending_file(dir.path(), "bukkit.yml", &staged).unwrap();

        assert_eq!(applied, 1);
        let note = note.unwrap();
        assert!(note.contains("bukkit.yml.bak"), "{note}");
        assert!(!note.contains('\u{2014}'), "{note}");
        assert_eq!(
            fs::read_to_string(dir.path().join("bukkit.yml")).unwrap(),
            "edited: true\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("bukkit.yml.bak")).unwrap(),
            "rewritten: true\n"
        );
    }

    #[test]
    fn a_backup_never_replaces_an_earlier_one() {
        // BUG-137
        let dir = tempfile::tempdir().unwrap();
        let keep = |text: &str| keep_as_backup(dir.path(), "velocity.toml", text.as_bytes());
        for (text, name) in [
            ("one", "velocity.toml.bak"),
            ("two", "velocity.toml.2.bak"),
            ("three", "velocity.toml.3.bak"),
            // Already kept: no second copy.
            ("two", "velocity.toml.2.bak"),
        ] {
            assert_eq!(keep(text).unwrap(), name);
            assert_eq!(fs::read_to_string(dir.path().join(name)).unwrap(), text);
        }
        assert_eq!(
            fs::read_to_string(dir.path().join("velocity.toml.bak")).unwrap(),
            "one"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_backup_is_no_more_readable_than_its_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("forwarding.secret");
        fs::write(&secret, "one").unwrap();
        fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();

        let backup = keep_as_backup(dir.path(), "forwarding.secret", b"two").unwrap();

        let mode = fs::metadata(dir.path().join(backup))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
