//! Settings saved while a server's JVM runs. A running server reads its config
//! at boot (and rewrites server.properties then), so a save while it runs is
//! staged in the `.mserve-pending.json` sidecar instead, and the start path
//! applies it before the next launch reads mserve.json. That covers a restart,
//! auto-restart, a wake from sleep and an app restart in between alike.
//!
//! The sidecar (camelCase, every key optional, an empty set means no file):
//!
//! ```json
//! {
//!   "mserve": { "ram": 6.0, "rcon_enabled": false },
//!   "properties": { "motd": "A \\u00A7aGreen server", "max-players": "40" },
//!   "jar": { "sourceName": "paper-1.21.4-120.jar" },
//!   "files": { "bukkit.yml": { "kind": "text", "content": "…", "baseHash": "…" } }
//! }
//! ```
//!
//! - `mserve`: whole top-level mserve.json values, already normalized, written
//!   over the file's own (`patch_mserve_json`).
//! - `properties`: server.properties values in `.properties` form, merged key by
//!   key into the file (`apply_properties`), so the server's own rewrite of the
//!   other keys is kept.
//! - `jar`: a new server jar, waiting in the server directory as
//!   [`PENDING_JAR_FILE`] (the wizard's download folder is swept after a day).
//!   It replaces the jar mserve.json names, which keeps its file name.
//! - `files`: staged config files by file name: row changes to the player
//!   lists, merged row by row, or a whole edited file (see [`files`]). A file
//!   name is a name in the server directory, or one of
//!   [`NESTED_STAGEABLE_FILES`].
//!
//! A staged value equal to the saved one is dropped from the set, so the set is
//! always "what would change".

mod files;

pub(in crate::app) use files::*;

use super::core::{rename_over, replace_file};
use super::{
    apply_properties, disable_rcon, get_runtime_config, patch_mserve_json, property_entries,
    property_value, unescape_property_value,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

pub(in crate::app) const PENDING_SETTINGS_FILE: &str = ".mserve-pending.json";
/// The staged server jar. No `.jar` extension, so nothing that looks for the
/// server's jar in its directory picks it up.
pub(in crate::app) const PENDING_JAR_FILE: &str = ".mserve-pending-jar";

/// Serializes every read-modify-write of the sidecar (staging, applying,
/// discarding), so a save can't slip between a start's read and its clear.
static PENDING_LOCK: Mutex<()> = Mutex::new(());

fn lock_pending() -> MutexGuard<'static, ()> {
    PENDING_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct PendingJar {
    /// The file name the jar was chosen as, for display.
    pub(in crate::app) source_name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct PendingSettings {
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub(in crate::app) mserve: Map<String, Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(in crate::app) properties: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::app) jar: Option<PendingJar>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(in crate::app) files: BTreeMap<String, PendingFile>,
}

impl PendingSettings {
    /// How many changes wait for the next start: one per mserve.json key,
    /// server.properties key, player list row, whole staged file, and the jar.
    pub(in crate::app) fn count(&self) -> usize {
        self.mserve.len()
            + self.properties.len()
            + self.files.values().map(PendingFile::count).sum::<usize>()
            + usize::from(self.jar.is_some())
    }

    pub(in crate::app) fn is_empty(&self) -> bool {
        self.count() == 0
    }

    /// Stages each mserve.json value, or drops it from the set when it equals
    /// the saved one (`saved` is the file as mserve would write it).
    pub(in crate::app) fn stage_mserve(
        &mut self,
        saved: &Map<String, Value>,
        staged: impl IntoIterator<Item = (String, Value)>,
    ) {
        for (key, value) in staged {
            if saved.get(&key) == Some(&value) {
                self.mserve.remove(&key);
            } else {
                self.mserve.insert(key, value);
            }
        }
    }

    /// Stages server.properties values given in `.properties` form, or drops
    /// one from the set when the file (`current`, decoded) already reads the same.
    pub(in crate::app) fn stage_properties(&mut self, current: &str, updates: &[(String, String)]) {
        for (key, value) in updates {
            if property_value(current, key).as_deref() == Some(&unescape_property_value(value)) {
                self.properties.remove(key);
            } else {
                self.properties.insert(key.clone(), value.clone());
            }
        }
    }

    /// Stages a whole edited server.properties: `next` is the editor's text and
    /// `loaded` the text it was opened with (the file with the pending values
    /// in it; without one, that view is built from `current` now). Only the keys
    /// the user changed are merged into the staged set, so a key the server
    /// rewrote since, or one staged by another save, keeps its value. A key
    /// staged back to the file's value is dropped. Returns the file's keys the
    /// user deleted: removing a key can't be merged in, so it isn't staged.
    pub(in crate::app) fn stage_properties_text(
        &mut self,
        current: &str,
        loaded: Option<&str>,
        next: &str,
    ) -> Vec<String> {
        let loaded = loaded.map_or_else(
            || super::with_properties(current, &self.property_updates()),
            str::to_string,
        );
        let next_entries = property_entries(next);
        for (key, value) in &next_entries {
            if property_value(&loaded, key).as_ref() == Some(value) {
                continue;
            }
            if property_value(current, key).as_ref() == Some(value) {
                self.properties.remove(key);
            } else {
                self.properties
                    .insert(key.clone(), super::escape_property_value(value));
            }
        }
        let mut removed = vec![];
        for (key, _) in property_entries(&loaded) {
            if next_entries.iter().any(|(next_key, _)| *next_key == key) {
                continue;
            }
            self.properties.remove(&key);
            if property_value(current, &key).is_some() {
                removed.push(key);
            }
        }
        removed
    }

    /// Stages a whole edited file (`content`), keeping the hash of the text it
    /// was first edited from: `loaded`, else the file as it is now. Staging the
    /// file's own text drops it. Returns whether it is staged.
    pub(in crate::app) fn stage_text_file(
        &mut self,
        name: &str,
        current: Option<&str>,
        loaded: Option<&str>,
        content: String,
    ) -> bool {
        if current == Some(content.as_str()) {
            self.files.remove(name);
            return false;
        }
        let base_hash = match self.files.get(name) {
            Some(PendingFile::Text { base_hash, .. }) => base_hash.clone(),
            _ => content_hash(loaded.or(current).unwrap_or_default().as_bytes()),
        };
        self.files
            .insert(name.to_string(), PendingFile::Text { content, base_hash });
        true
    }

    /// Stages row changes to a player list. `disk` is the file's rows now
    /// (`None` when it can't be read), `settled` the rows a command just
    /// changed on the server (whatever was staged for them is dropped first).
    pub(in crate::app) fn stage_list_rows(
        &mut self,
        list: PlayerList,
        disk: Option<&[Map<String, Value>]>,
        settled: &[String],
        changes: Vec<(String, PendingRow)>,
    ) {
        let name = list.file_name();
        let mut rows = match self.files.remove(name) {
            Some(PendingFile::Rows { rows }) => rows,
            _ => BTreeMap::new(),
        };
        for key in settled {
            rows.remove(key);
        }
        for (key, change) in changes {
            let on_disk = match disk {
                Some(disk) => find_row(list, disk, &change)
                    .map_or(OnDisk::Missing, |index| OnDisk::Row(&disk[index])),
                None => OnDisk::Unknown,
            };
            stage_row(&mut rows, key, change, on_disk);
        }
        if !rows.is_empty() {
            self.files
                .insert(name.to_string(), PendingFile::Rows { rows });
        }
    }

    /// A config file's text as the editor shows it: with its staged changes.
    pub(in crate::app) fn file_view(&self, name: &str, text: String) -> String {
        match (self.files.get(name), PlayerList::from_file_name(name)) {
            (Some(PendingFile::Text { content, .. }), _) => content.clone(),
            (Some(PendingFile::Rows { rows }), Some(list)) => {
                merged_list_text(list, &text, rows).unwrap_or(text)
            }
            _ => text,
        }
    }

    /// The staged properties as `apply_properties` takes them.
    pub(in crate::app) fn property_updates(&self) -> Vec<(&str, String)> {
        self.properties
            .iter()
            .map(|(key, value)| (key.as_str(), value.clone()))
            .collect()
    }
}

fn pending_path(directory: &Path) -> PathBuf {
    directory.join(PENDING_SETTINGS_FILE)
}

pub(in crate::app) fn pending_jar_path(directory: &Path) -> PathBuf {
    directory.join(PENDING_JAR_FILE)
}

fn read_unlocked(directory: &Path) -> Result<PendingSettings, String> {
    match fs::read_to_string(pending_path(directory)) {
        Ok(text) => serde_json::from_str(&text)
            .map_err(|err| format!("{PENDING_SETTINGS_FILE} is not valid: {err}")),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(PendingSettings::default()),
        Err(err) => Err(format!("Could not read {PENDING_SETTINGS_FILE}: {err}")),
    }
}

fn remove_if_present(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!(
            "Could not remove {}: {err}",
            path.file_name().unwrap_or_default().to_string_lossy()
        )),
    }
}

/// Writes the set, or removes the sidecar when it is empty. A staged jar that
/// the set no longer names is removed too.
fn write_unlocked(directory: &Path, pending: &PendingSettings) -> Result<(), String> {
    if pending.jar.is_none() {
        remove_if_present(&pending_jar_path(directory))?;
    }
    if pending.is_empty() {
        return remove_if_present(&pending_path(directory));
    }
    let bytes = serde_json::to_vec_pretty(pending).map_err(|err| err.to_string())?;
    replace_file(&pending_path(directory), &bytes)
        .map_err(|err| format!("Could not save {PENDING_SETTINGS_FILE}: {err}"))
}

/// The changes waiting for the server's next start (none without a sidecar).
pub(in crate::app) fn read_pending_settings(directory: &Path) -> Result<PendingSettings, String> {
    let _guard = lock_pending();
    read_unlocked(directory)
}

/// Read-modify-write of the set under the sidecar lock. `change` may also
/// touch the staged jar file. Returns its result and the set as saved.
pub(in crate::app) fn update_pending_settings<T>(
    directory: &Path,
    change: impl FnOnce(&mut PendingSettings) -> Result<T, String>,
) -> Result<(T, PendingSettings), String> {
    let _guard = lock_pending();
    let mut pending = read_unlocked(directory)?;
    let result = change(&mut pending)?;
    write_unlocked(directory, &pending)?;
    Ok((result, pending))
}

/// Drops every staged change, and the staged jar with them.
pub(in crate::app) fn discard_pending_settings_files(directory: &Path) -> Result<(), String> {
    let _guard = lock_pending();
    write_unlocked(directory, &PendingSettings::default())
}

/// Drops what is staged for a config file (the server.properties keys, or a
/// staged file), after a restore put back the file: applying it on the next
/// start would undo part of the restore.
pub(in crate::app) fn forget_pending_file(directory: &Path, name: &str) -> Result<(), String> {
    update_pending_settings(directory, |pending| {
        if name == "server.properties" {
            pending.properties.clear();
        } else {
            pending.files.remove(name);
        }
        Ok(())
    })
    .map(|_| ())
}

/// Drops the staged mserve.json keys and jar, after a repair rewrote the file
/// from the values the user chose.
pub(in crate::app) fn forget_pending_mserve(directory: &Path) -> Result<(), String> {
    update_pending_settings(directory, |pending| {
        pending.mserve.clear();
        pending.jar = None;
        Ok(())
    })
    .map(|_| ())
}

/// Copies `source` into the server directory as the staged jar. Call it from
/// `update_pending_settings`, so a start can't apply a half-copied jar.
pub(in crate::app) fn copy_pending_jar(
    directory: &Path,
    source: &Path,
) -> Result<PendingJar, String> {
    if !source.is_file() {
        return Err("Selected jar file does not exist.".to_string());
    }
    let target = pending_jar_path(directory);
    let temp = directory.join(format!(
        "{PENDING_JAR_FILE}.{:08x}.tmp",
        rand::random::<u32>()
    ));
    let copied = fs::copy(source, &temp)
        .map_err(|err| format!("Could not copy the new jar into the server folder: {err}"))
        .and_then(|_| {
            rename_over(&temp, &target).map_err(|err| format!("Could not stage the new jar: {err}"))
        });
    if copied.is_err() {
        let _ = fs::remove_file(&temp);
    }
    copied?;
    Ok(PendingJar {
        source_name: source
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    })
}

/// What applying the staged set did, for the console.
#[derive(Debug, Default, PartialEq)]
pub(in crate::app) struct PendingApplyReport {
    pub(in crate::app) applied: usize,
    /// Lines about something applied that the user should know about (a
    /// server's own version of a file kept as `.bak`).
    pub(in crate::app) notes: Vec<String>,
    /// One plain-language line per part that failed. Those changes stay staged.
    pub(in crate::app) failures: Vec<String>,
}

impl PendingApplyReport {
    /// The console lines to show: the count applied, the notes, then each failure.
    pub(in crate::app) fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        match self.applied {
            0 => {}
            1 => lines.push("Applied 1 pending setting.".to_string()),
            count => lines.push(format!("Applied {count} pending settings.")),
        }
        lines.extend(self.notes.iter().cloned());
        lines.extend(self.failures.iter().cloned());
        lines
    }
}

/// Replaces the server's jar with the staged one.
fn swap_in_pending_jar(directory: &Path) -> Result<(), String> {
    let config = get_runtime_config(directory)?;
    let file = config.file.trim();
    if file.is_empty() {
        return Err("mserve.json names no server jar.".to_string());
    }
    let staged = pending_jar_path(directory);
    if !staged.is_file() {
        return Err(format!("{PENDING_JAR_FILE} is missing."));
    }
    rename_over(&staged, &directory.join(file)).map_err(|err| err.to_string())
}

/// Applies the staged set to the server's files, for a start that is about to
/// read them (and for a save made while no JVM runs, which applies it first).
/// Each part applies on its own: one that fails stays staged and is reported,
/// the rest is applied. The server then starts with its old value for the
/// failed part, which is still a consistent config, so a failure never blocks
/// the start. The jar and the provider metadata that came with it apply
/// together, so a jar that can't be swapped in never runs under the new
/// version's metadata. Staged files apply one by one, each like the rest.
pub(in crate::app) fn apply_pending_settings(directory: &Path) -> PendingApplyReport {
    let _guard = lock_pending();
    let mut report = PendingApplyReport::default();
    let mut pending = match read_unlocked(directory) {
        Ok(pending) => pending,
        Err(err) => {
            // Set aside, so it isn't retried (and reported) on every start.
            let aside = directory.join(format!("{PENDING_SETTINGS_FILE}.bad"));
            let _ = fs::rename(pending_path(directory), &aside);
            report.failures.push(format!(
                "Pending settings were not applied. {err} It was kept as {PENDING_SETTINGS_FILE}.bad."
            ));
            return report;
        }
    };
    if pending.is_empty() {
        return report;
    }

    let mut held_back: Vec<&str> = Vec::new();
    if let Some(jar) = pending.jar.clone() {
        match swap_in_pending_jar(directory) {
            Ok(()) => {
                report.applied += 1;
                pending.jar = None;
            }
            Err(err) => {
                held_back.push("provider");
                report.failures.push(format!(
                    "The new server jar ({}) was not swapped in, so the server starts with its current jar. It stays pending. {err}",
                    jar.source_name
                ));
            }
        }
    }

    let mserve: Vec<(String, Value)> = pending
        .mserve
        .iter()
        .filter(|(key, _)| !held_back.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    if !mserve.is_empty() {
        // Turning mserve's RCON off also turns it off in server.properties, as
        // the toggle does on a stopped server.
        let rcon_off = mserve
            .iter()
            .any(|(key, value)| key == "rcon_enabled" && *value == Value::Bool(false));
        let updates: Vec<(&str, Value)> = mserve
            .iter()
            .map(|(key, value)| (key.as_str(), value.clone()))
            .collect();
        let written = if rcon_off {
            disable_rcon(directory)
        } else {
            Ok(())
        }
        .and_then(|()| patch_mserve_json(directory, &updates));
        match written {
            Ok(()) => {
                report.applied += mserve.len();
                for (key, _) in &mserve {
                    pending.mserve.remove(key);
                }
            }
            Err(err) => report.failures.push(format!(
                "Pending changes to mserve.json were not applied. They stay pending. {err}"
            )),
        }
    }

    if !pending.properties.is_empty() {
        match apply_properties(directory, &pending.property_updates()) {
            Ok(()) => {
                report.applied += pending.properties.len();
                pending.properties.clear();
            }
            Err(err) => report.failures.push(format!(
                "Pending changes to server.properties were not applied. They stay pending. {err}"
            )),
        }
    }

    apply_files(directory, &mut pending, &mut report);

    if let Err(err) = write_unlocked(directory, &pending) {
        report.failures.push(err);
    }
    report
}

/// Applies the staged config files: a player list's rows merge into the file,
/// a whole file replaces it (keeping the server's version when it changed it).
fn apply_files(directory: &Path, pending: &mut PendingSettings, report: &mut PendingApplyReport) {
    let names: Vec<String> = pending.files.keys().cloned().collect();
    for name in names {
        if !is_stageable_file_name(&name) {
            pending.files.remove(&name);
            report.failures.push(format!(
                "A pending change to \"{name}\" was dropped: it is not a file in the server folder."
            ));
            continue;
        }
        let Some(file) = pending.files.get(&name) else {
            continue;
        };
        match apply_pending_file(directory, &name, file) {
            Ok((applied, note)) => {
                report.applied += applied;
                report.notes.extend(note);
                pending.files.remove(&name);
            }
            Err(err) => report.failures.push(format!(
                "Pending changes to {name} were not applied. They stay pending. {err}"
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn server(mserve: Value) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("mserve.json"), mserve.to_string()).unwrap();
        dir
    }

    fn read_json(path: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn a_value_equal_to_the_saved_one_leaves_the_set() {
        let saved = json!({ "ram": 4.0, "auto_restart": false });
        let saved = saved.as_object().unwrap();
        let mut pending = PendingSettings::default();

        pending.stage_mserve(saved, [("ram".to_string(), json!(6.0))]);
        assert_eq!(pending.mserve.get("ram"), Some(&json!(6.0)));

        // Saving again replaces it, and saving the saved value drops it.
        pending.stage_mserve(saved, [("ram".to_string(), json!(8.0))]);
        assert_eq!(pending.mserve.get("ram"), Some(&json!(8.0)));
        pending.stage_mserve(saved, [("ram".to_string(), json!(4.0))]);
        assert!(pending.is_empty());

        let mut pending = PendingSettings::default();
        pending.stage_properties("motd=Hi\n", &[("motd".to_string(), "Hi".to_string())]);
        assert!(pending.is_empty());
        // Compared as the server reads them: `\u00A7` is the section sign.
        pending.stage_properties(
            "motd=\u{a7}aHi\n",
            &[("motd".to_string(), r"\u00A7aHi".to_string())],
        );
        assert!(pending.is_empty());
    }

    #[test]
    fn a_whole_file_stages_only_the_keys_that_differ() {
        let mut pending = PendingSettings::default();
        let current = "# comment\nmotd=Hi\nmax-players=20\npvp=true\n";
        let removed = pending.stage_properties_text(
            current,
            Some(current),
            "motd=Hello there\nmax-players=20\nnew-key=1\n",
        );
        assert_eq!(
            pending.properties,
            BTreeMap::from([
                ("motd".to_string(), "Hello there".to_string()),
                ("new-key".to_string(), "1".to_string()),
            ])
        );
        assert_eq!(removed, ["pvp"]);

        // The editor shows the pending values; putting one back unstages it.
        let loaded = "motd=Hello there\nmax-players=20\nnew-key=1\n";
        pending.stage_properties_text(
            current,
            Some(loaded),
            "motd=Hi\nmax-players=20\nnew-key=1\n",
        );
        assert_eq!(pending.properties.keys().collect::<Vec<_>>(), ["new-key"]);
    }

    #[test]
    fn a_whole_file_keeps_what_the_server_or_another_save_changed_since_it_loaded() {
        let mut pending = PendingSettings::default();
        // Staged by another save after the editor opened.
        pending
            .properties
            .insert("difficulty".to_string(), "hard".to_string());
        // The editor opened before the server's boot rewrite added a key and
        // changed another one.
        let loaded = "motd=Hi\nmax-players=20\ndifficulty=easy\n";
        let current = "motd=Hi\nmax-players=30\ndifficulty=easy\nnew-key=1\n";
        let removed = pending.stage_properties_text(
            current,
            Some(loaded),
            "motd=Hello\nmax-players=20\ndifficulty=easy\n",
        );
        assert_eq!(
            pending.properties,
            BTreeMap::from([
                ("difficulty".to_string(), "hard".to_string()),
                ("motd".to_string(), "Hello".to_string()),
            ])
        );
        assert!(removed.is_empty());
    }

    #[test]
    fn apply_merges_properties_key_by_key_and_clears_the_sidecar() {
        let dir = server(json!({ "id": "srv", "file": "server.jar", "ram": 4.0 }));
        update_pending_settings(dir.path(), |pending| {
            pending.mserve.insert("ram".to_string(), json!(6.0));
            pending
                .properties
                .insert("motd".to_string(), "Staged".to_string());
            pending
                .properties
                .insert("max-players".to_string(), "40".to_string());
            Ok(())
        })
        .unwrap();
        // The running server rewrote the file after the stage, with a key and a
        // comment of its own.
        fs::write(
            dir.path().join("server.properties"),
            "#Minecraft server properties\nmotd=Old\nlevel-seed=123\nmax-players=20\n",
        )
        .unwrap();

        let report = apply_pending_settings(dir.path());

        assert_eq!(report.applied, 3);
        assert_eq!(report.lines(), ["Applied 3 pending settings."]);
        assert_eq!(
            fs::read_to_string(dir.path().join("server.properties")).unwrap(),
            "#Minecraft server properties\nmotd=Staged\nlevel-seed=123\nmax-players=40\n"
        );
        assert_eq!(
            read_json(&dir.path().join("mserve.json"))["ram"],
            json!(6.0)
        );
        assert!(!dir.path().join(PENDING_SETTINGS_FILE).exists());
        // Nothing left to apply on the next start.
        assert_eq!(
            apply_pending_settings(dir.path()),
            PendingApplyReport::default()
        );
    }

    #[test]
    fn the_staged_jar_replaces_the_server_jar_with_its_provider() {
        let dir = server(json!({
            "id": "srv", "file": "server.jar", "provider": { "name": "paper", "file": "server.jar",
            "provider_version": "1", "minecraft_version": "1.21.3", "jdk_versions": [21],
            "supported_telemetry": [], "stable": true }
        }));
        fs::write(dir.path().join("server.jar"), "old").unwrap();
        let download = tempfile::tempdir().unwrap();
        let source = download.path().join("paper-1.21.4.jar");
        fs::write(&source, "new").unwrap();
        update_pending_settings(dir.path(), |pending| {
            pending.jar = Some(copy_pending_jar(dir.path(), &source)?);
            pending.mserve.insert(
                "provider".to_string(),
                json!({ "name": "paper", "minecraft_version": "1.21.4" }),
            );
            Ok(())
        })
        .unwrap();
        // The download folder may be swept before the next start.
        fs::remove_file(&source).unwrap();

        let report = apply_pending_settings(dir.path());

        assert_eq!(report.lines(), ["Applied 2 pending settings."]);
        assert_eq!(
            fs::read_to_string(dir.path().join("server.jar")).unwrap(),
            "new"
        );
        assert!(!pending_jar_path(dir.path()).exists());
        assert_eq!(
            read_json(&dir.path().join("mserve.json"))["provider"]["minecraft_version"],
            "1.21.4"
        );
    }

    #[test]
    fn a_jar_that_cannot_be_swapped_in_keeps_its_provider_pending() {
        let dir = server(json!({ "id": "srv", "file": "server.jar", "ram": 4.0 }));
        // A staged jar whose file went missing.
        update_pending_settings(dir.path(), |pending| {
            pending.jar = Some(PendingJar {
                source_name: "paper.jar".to_string(),
            });
            pending
                .mserve
                .insert("provider".to_string(), json!({ "name": "paper" }));
            pending.mserve.insert("ram".to_string(), json!(6.0));
            Ok(())
        })
        .unwrap();
        // write_unlocked keeps the jar entry, but the file isn't there.
        let report = apply_pending_settings(dir.path());

        assert_eq!(report.applied, 1);
        assert_eq!(report.failures.len(), 1);
        assert!(
            report.failures[0].contains("paper.jar"),
            "{:?}",
            report.failures
        );
        let config = read_json(&dir.path().join("mserve.json"));
        assert_eq!(config["ram"], json!(6.0));
        assert!(config.get("provider").is_none());
        let left = read_pending_settings(dir.path()).unwrap();
        assert!(left.jar.is_some());
        assert_eq!(left.mserve.keys().collect::<Vec<_>>(), ["provider"]);
    }

    #[test]
    fn turning_rcon_off_while_running_applies_like_the_toggle() {
        let dir = server(json!({ "id": "srv", "file": "server.jar" }));
        fs::write(dir.path().join("server.properties"), "enable-rcon=true\n").unwrap();
        update_pending_settings(dir.path(), |pending| {
            pending
                .mserve
                .insert("rcon_enabled".to_string(), json!(false));
            Ok(())
        })
        .unwrap();

        assert_eq!(apply_pending_settings(dir.path()).applied, 1);
        assert_eq!(
            fs::read_to_string(dir.path().join("server.properties")).unwrap(),
            "enable-rcon=false\n"
        );
        assert_eq!(
            read_json(&dir.path().join("mserve.json"))["rcon_enabled"],
            false
        );
    }

    #[test]
    fn staged_files_apply_with_the_rest_and_a_backup_note() {
        let dir = server(json!({ "id": "srv", "file": "server.jar" }));
        fs::write(dir.path().join("bukkit.yml"), "loaded: 1\n").unwrap();
        fs::write(
            dir.path().join(OPS_FILE),
            r#"[{"uuid":"069a79f4-44e9-4726-a5be-fca90e38aaf5","name":"Notch","level":4}]"#,
        )
        .unwrap();
        update_pending_settings(dir.path(), |pending| {
            pending.stage_text_file(
                "bukkit.yml",
                Some("loaded: 1\n"),
                Some("loaded: 1\n"),
                "edited: 1\n".to_string(),
            );
            let notch = json!({ "uuid": "069a79f4-44e9-4726-a5be-fca90e38aaf5", "name": "Notch" });
            let notch = notch.as_object().unwrap();
            pending.stage_list_rows(
                PlayerList::Ops,
                Some(&[]),
                &[],
                vec![(
                    "069a79f4-44e9-4726-a5be-fca90e38aaf5".to_string(),
                    PendingRow::new(
                        RowChange::Update,
                        notch,
                        json!({ "level": 2 }).as_object().unwrap().clone(),
                    ),
                )],
            );
            pending.mserve.insert("ram".to_string(), json!(2.0));
            Ok(())
        })
        .unwrap();
        assert_eq!(read_pending_settings(dir.path()).unwrap().count(), 3);
        // The running server rewrote bukkit.yml after the edit was staged.
        fs::write(dir.path().join("bukkit.yml"), "server: 1\n").unwrap();

        let report = apply_pending_settings(dir.path());

        assert_eq!(report.applied, 3);
        assert_eq!(report.failures, Vec::<String>::new());
        let lines = report.lines();
        assert_eq!(lines[0], "Applied 3 pending settings.");
        assert!(lines[1].contains("bukkit.yml.bak"), "{lines:?}");
        assert_eq!(
            fs::read_to_string(dir.path().join("bukkit.yml")).unwrap(),
            "edited: 1\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("bukkit.yml.bak")).unwrap(),
            "server: 1\n"
        );
        assert_eq!(read_json(&dir.path().join(OPS_FILE))[0]["level"], json!(2));
        assert!(!dir.path().join(PENDING_SETTINGS_FILE).exists());
    }

    #[test]
    fn a_staged_file_that_cannot_apply_stays_pending() {
        let dir = server(json!({ "id": "srv", "file": "server.jar" }));
        fs::write(dir.path().join(OPS_FILE), "{ not a list").unwrap();
        update_pending_settings(dir.path(), |pending| {
            let alex = json!({ "uuid": "ec561538-f3fd-461d-aff5-086b22154bce", "name": "Alex" });
            let alex = alex.as_object().unwrap();
            pending.stage_list_rows(
                PlayerList::Ops,
                Some(&[]),
                &[],
                vec![(
                    "ec561538-f3fd-461d-aff5-086b22154bce".to_string(),
                    PendingRow::new(RowChange::Add, alex, alex.clone()),
                )],
            );
            Ok(())
        })
        .unwrap();

        let report = apply_pending_settings(dir.path());

        assert_eq!(report.applied, 0);
        assert_eq!(report.failures.len(), 1);
        assert!(
            report.failures[0].contains(OPS_FILE),
            "{:?}",
            report.failures
        );
        assert_eq!(read_pending_settings(dir.path()).unwrap().count(), 1);
        assert_eq!(
            fs::read_to_string(dir.path().join(OPS_FILE)).unwrap(),
            "{ not a list"
        );
    }

    #[test]
    fn a_restored_file_drops_what_was_staged_for_it() {
        let dir = server(json!({ "id": "srv", "file": "server.jar" }));
        update_pending_settings(dir.path(), |pending| {
            pending.stage_text_file("bukkit.yml", Some("a"), Some("a"), "b".to_string());
            pending.stage_text_file("spigot.yml", Some("a"), Some("a"), "b".to_string());
            pending
                .properties
                .insert("motd".to_string(), "Hi".to_string());
            Ok(())
        })
        .unwrap();

        forget_pending_file(dir.path(), "bukkit.yml").unwrap();
        forget_pending_file(dir.path(), "server.properties").unwrap();

        let left = read_pending_settings(dir.path()).unwrap();
        assert_eq!(left.files.keys().collect::<Vec<_>>(), ["spigot.yml"]);
        assert!(left.properties.is_empty());
    }

    #[test]
    fn a_whole_file_keeps_the_hash_it_was_first_edited_from() {
        let mut pending = PendingSettings::default();
        assert!(pending.stage_text_file(
            "bukkit.yml",
            Some("disk"),
            Some("disk"),
            "one".to_string()
        ));
        // Edited again from the staged text the editor now shows.
        assert!(pending.stage_text_file(
            "bukkit.yml",
            Some("disk"),
            Some("one"),
            "two".to_string()
        ));
        assert_eq!(
            pending.files["bukkit.yml"],
            PendingFile::Text {
                content: "two".to_string(),
                base_hash: content_hash(b"disk")
            }
        );
        assert_eq!(pending.file_view("bukkit.yml", "disk".to_string()), "two");
        // Put back to the file's own text: nothing to stage.
        assert!(!pending.stage_text_file(
            "bukkit.yml",
            Some("disk"),
            Some("two"),
            "disk".to_string()
        ));
        assert!(pending.is_empty());
    }

    #[test]
    fn an_unreadable_sidecar_is_set_aside_and_reported() {
        let dir = server(json!({ "id": "srv", "file": "server.jar" }));
        fs::write(dir.path().join(PENDING_SETTINGS_FILE), "{ not json").unwrap();

        let report = apply_pending_settings(dir.path());

        assert_eq!(report.applied, 0);
        assert_eq!(report.failures.len(), 1);
        assert!(!dir.path().join(PENDING_SETTINGS_FILE).exists());
        assert!(
            dir.path()
                .join(format!("{PENDING_SETTINGS_FILE}.bad"))
                .exists()
        );
    }

    #[test]
    fn discarding_removes_the_sidecar_and_the_staged_jar() {
        let dir = server(json!({ "id": "srv", "file": "server.jar" }));
        let source = dir.path().join("download.jar");
        fs::write(&source, "new").unwrap();
        update_pending_settings(dir.path(), |pending| {
            pending.jar = Some(copy_pending_jar(dir.path(), &source)?);
            Ok(())
        })
        .unwrap();
        assert!(pending_jar_path(dir.path()).exists());

        discard_pending_settings_files(dir.path()).unwrap();

        assert!(!pending_jar_path(dir.path()).exists());
        assert!(!dir.path().join(PENDING_SETTINGS_FILE).exists());
        assert!(read_pending_settings(dir.path()).unwrap().is_empty());
    }

    #[test]
    fn one_pending_setting_reads_in_the_singular() {
        let report = PendingApplyReport {
            applied: 1,
            ..PendingApplyReport::default()
        };
        assert_eq!(report.lines(), ["Applied 1 pending setting."]);
    }
}
