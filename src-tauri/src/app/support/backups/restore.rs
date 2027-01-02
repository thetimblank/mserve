//! Restoring a backup over a server.

use super::file_ops::copy_dir_filtered;
use super::sources::{CONFIG_SCOPE_DIR, CONFIG_SCOPE_FILES};
use super::worlds::world_restore_plan;
use crate::app::support::{NESTED_STAGEABLE_FILES, copy_over, forget_pending_file};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::Mutex;

/// Server keys with a backup restore in progress. Starts are refused for them
/// (checked under the runtime lock in `start_server_internal`).
static RESTORING: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Marks a server as being restored until dropped.
pub(in crate::app) struct RestoreClaim(String);

impl Drop for RestoreClaim {
    fn drop(&mut self) {
        RESTORING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.0);
    }
}

/// Claims `key` for a restore. Callers hold the runtime lock while claiming, so
/// a start can't slip in between their "is it stopped" check and the claim.
pub(in crate::app) fn claim_restore(key: String) -> Result<RestoreClaim, String> {
    let mut restoring = RESTORING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !restoring.insert(key.clone()) {
        return Err("A backup restore is already running for this server.".to_string());
    }
    Ok(RestoreClaim(key))
}

pub(in crate::app) fn is_restoring(key: &str) -> bool {
    RESTORING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains(key)
}

/// The keys of the servers being restored.
pub(in crate::app) fn servers_being_restored() -> Vec<String> {
    RESTORING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .cloned()
        .collect()
}

/// Restores everything a backup contains back into the server: worlds (the
/// folders the snapshot takes as worlds, see `is_world_folder`, into the folders
/// `world_restore_plan` picks), the plugins/mods folders, and captured config
/// files. Returns the restored scope items.
pub(in crate::app) fn restore_backup_contents(
    server_directory: &Path,
    backup_directory: &Path,
) -> Result<Vec<String>, String> {
    let mut restored = vec![];

    // Planned before the config files below change what it reads.
    let worlds = world_restore_plan(server_directory, backup_directory)?.writes;
    if !worlds.is_empty() {
        for write in &worlds {
            if write.destination.exists() {
                fs::remove_dir_all(&write.destination).map_err(|err| err.to_string())?;
            }
            copy_dir_filtered(&write.source, &write.destination)?;
        }
        restored.push("worlds".to_string());
    }

    for dir in ["plugins", "mods"] {
        let source = backup_directory.join(dir);
        if !source.is_dir() {
            continue;
        }
        let destination = server_directory.join(dir);
        if destination.exists() {
            fs::remove_dir_all(&destination).map_err(|err| err.to_string())?;
        }
        copy_dir_filtered(&source, &destination)?;
        restored.push(dir.to_string());
    }

    let mut restored_configs = false;
    for file in CONFIG_SCOPE_FILES {
        let source = backup_directory.join(file);
        if !source.is_file() {
            continue;
        }
        copy_over(&source, &server_directory.join(file)).map_err(|err| err.to_string())?;
        restored_configs = true;
        // Staged changes would undo part of the restore on the next start.
        if let Err(err) = forget_pending_file(server_directory, file) {
            eprintln!("Could not drop the pending changes to {file} after a restore: {err}");
        }
    }
    let config_dir_source = backup_directory.join(CONFIG_SCOPE_DIR);
    if config_dir_source.is_dir() {
        let destination = server_directory.join(CONFIG_SCOPE_DIR);
        if destination.exists() {
            fs::remove_dir_all(&destination).map_err(|err| err.to_string())?;
        }
        copy_dir_filtered(&config_dir_source, &destination)?;
        restored_configs = true;
        for file in NESTED_STAGEABLE_FILES {
            if let Err(err) = forget_pending_file(server_directory, file) {
                eprintln!("Could not drop the pending changes to {file} after a restore: {err}");
            }
        }
    }
    if restored_configs {
        restored.push("configs".to_string());
    }

    if restored.is_empty() {
        return Err("Selected backup has no restorable contents.".to_string());
    }

    Ok(restored)
}

#[cfg(test)]
mod tests {
    use super::super::metadata::read_backup_metadata;
    use super::super::snapshot_before_restore;
    use super::super::test_support::{write_file, write_mserve_json};
    use super::*;

    use std::path::PathBuf;

    /// Runs the restore the way `restore_server_backup` does: safety snapshot,
    /// then restore. Returns the safety snapshot's directory.
    fn restore_with_safety_snapshot(server: &Path, backup: &Path) -> PathBuf {
        let (snapshot, _) = snapshot_before_restore(server, backup).unwrap();
        restore_backup_contents(server, backup).unwrap();
        PathBuf::from(snapshot.expect("a safety snapshot").directory)
    }

    #[test]
    fn pre_restore_snapshot_covers_everything_the_restore_overwrites() {
        // BUG-006: the scope is worlds only, but the backup also holds plugins,
        // mods and configs, which the restore replaces.
        let dir = tempfile::tempdir().unwrap();
        write_mserve_json(
            dir.path(),
            serde_json::json!({ "backup_scope": ["worlds"] }),
        );
        write_file(&dir.path().join("world").join("level.dat"), "current");
        write_file(&dir.path().join("plugins").join("B.jar"), "current plugin");
        write_file(&dir.path().join("mods").join("m.jar"), "current mod");
        write_file(&dir.path().join("config").join("c.yml"), "current config");
        write_file(&dir.path().join("ops.json"), "current ops");

        let backup = dir.path().join(".backups").join("older");
        write_file(&backup.join("world").join("level.dat"), "backup");
        write_file(&backup.join("plugins").join("A.jar"), "backup plugin");
        write_file(&backup.join("mods").join("n.jar"), "backup mod");
        write_file(&backup.join("config").join("d.yml"), "backup config");
        write_file(&backup.join("ops.json"), "backup ops");

        let snapshot = restore_with_safety_snapshot(dir.path(), &backup);

        assert!(!dir.path().join("plugins").join("B.jar").exists());
        let read = |path: PathBuf| fs::read_to_string(path).unwrap();
        assert_eq!(read(snapshot.join("world").join("level.dat")), "current");
        assert_eq!(
            read(snapshot.join("plugins").join("B.jar")),
            "current plugin"
        );
        assert_eq!(read(snapshot.join("mods").join("m.jar")), "current mod");
        assert_eq!(
            read(snapshot.join("config").join("c.yml")),
            "current config"
        );
        assert_eq!(read(snapshot.join("ops.json")), "current ops");
        assert_eq!(
            read_backup_metadata(&snapshot).unwrap().contents,
            vec!["worlds", "plugins", "mods", "configs"]
        );
        // The backup being restored is untouched.
        assert!(backup.join("plugins").join("A.jar").exists());
    }

    #[test]
    fn pre_restore_snapshot_captures_world_folders_the_scan_does_not_recognize() {
        // A world whose level.dat is gone isn't found by the world scan, but the
        // restore still replaces the same-named folder.
        let dir = tempfile::tempdir().unwrap();
        write_mserve_json(
            dir.path(),
            serde_json::json!({ "backup_scope": ["worlds"] }),
        );
        write_file(&dir.path().join("world").join("level.dat"), "current");
        write_file(
            &dir.path().join("survival").join("region").join("r.0.0.mca"),
            "current region",
        );

        let backup = dir.path().join(".backups").join("older");
        write_file(&backup.join("survival").join("level.dat"), "backup");

        let snapshot = restore_with_safety_snapshot(dir.path(), &backup);

        assert!(
            !dir.path()
                .join("survival")
                .join("region")
                .join("r.0.0.mca")
                .exists()
        );
        assert_eq!(
            fs::read_to_string(snapshot.join("survival").join("region").join("r.0.0.mca")).unwrap(),
            "current region"
        );
        assert!(snapshot.join("world").join("level.dat").exists());
    }

    #[test]
    fn a_restored_config_never_writes_into_the_existing_file() {
        // (BUG-126) A second name for the file shows what an in-place copy,
        // which a crash can cut off, would do to it.
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("server.properties");
        write_file(&config, "motd=current\n");
        fs::hard_link(&config, dir.path().join("original")).unwrap();
        let backup = dir.path().join(".backups").join("older");
        write_file(&backup.join("server.properties"), "motd=backup\n");

        restore_backup_contents(dir.path(), &backup).unwrap();

        assert_eq!(fs::read(&config).unwrap(), b"motd=backup\n");
        assert_eq!(
            fs::read(dir.path().join("original")).unwrap(),
            b"motd=current\n"
        );
    }

    fn backup_dir_names(server: &Path) -> Vec<String> {
        let mut names = fs::read_dir(server.join(".backups"))
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect::<Vec<String>>();
        names.sort();
        names
    }

    #[test]
    fn restore_skips_the_snapshot_when_nothing_it_replaces_exists() {
        // BUG-007: the world folder is gone, so there is nothing to protect. The
        // restore used to be refused with "Nothing to back up".
        let dir = tempfile::tempdir().unwrap();
        write_mserve_json(
            dir.path(),
            serde_json::json!({ "backup_scope": ["worlds"] }),
        );
        let backup = dir.path().join(".backups").join("older");
        write_file(&backup.join("world").join("level.dat"), "backup");

        let (snapshot, deleted) = snapshot_before_restore(dir.path(), &backup).unwrap();
        assert!(snapshot.is_none());
        assert_eq!(deleted, 0);
        restore_backup_contents(dir.path(), &backup).unwrap();

        assert_eq!(
            fs::read_to_string(dir.path().join("world").join("level.dat")).unwrap(),
            "backup"
        );
        // No (empty) safety snapshot was written next to the restored backup.
        assert_eq!(backup_dir_names(dir.path()), vec!["older"]);
    }

    #[test]
    fn restore_skips_the_snapshot_when_the_replaced_folders_are_empty() {
        // An emptied world folder holds nothing to protect, so no empty
        // snapshot takes a retention slot from a real backup.
        let dir = tempfile::tempdir().unwrap();
        write_mserve_json(
            dir.path(),
            serde_json::json!({ "backup_scope": ["worlds"], "backup_max_count": 1 }),
        );
        fs::create_dir_all(dir.path().join("world").join("region")).unwrap();
        let backup = dir.path().join(".backups").join("older");
        write_file(&backup.join("world").join("level.dat"), "backup");

        let (snapshot, deleted) = snapshot_before_restore(dir.path(), &backup).unwrap();
        assert!(snapshot.is_none());
        assert_eq!(deleted, 0);
        restore_backup_contents(dir.path(), &backup).unwrap();

        assert_eq!(
            fs::read_to_string(dir.path().join("world").join("level.dat")).unwrap(),
            "backup"
        );
        assert_eq!(backup_dir_names(dir.path()), vec!["older"]);
    }

    #[test]
    fn restore_still_snapshots_empty_files_it_replaces() {
        // A file that exists but weighs 0 bytes is still captured, never
        // deleted without a copy.
        let dir = tempfile::tempdir().unwrap();
        write_mserve_json(
            dir.path(),
            serde_json::json!({ "backup_scope": ["worlds"] }),
        );
        write_file(&dir.path().join("world").join("notes.txt"), "");
        let backup = dir.path().join(".backups").join("older");
        write_file(&backup.join("world").join("level.dat"), "backup");

        let snapshot = restore_with_safety_snapshot(dir.path(), &backup);

        assert!(!dir.path().join("world").join("notes.txt").exists());
        assert!(snapshot.join("world").join("notes.txt").is_file());
    }

    #[test]
    fn restoring_server_properties_drops_the_keys_staged_for_it() {
        use crate::app::support::{read_pending_settings, update_pending_settings};
        let dir = tempfile::tempdir().unwrap();
        let backup = tempfile::tempdir().unwrap();
        write_file(&dir.path().join("server.properties"), "motd=Now\n");
        write_file(&backup.path().join("server.properties"), "motd=Then\n");
        update_pending_settings(dir.path(), |pending| {
            pending
                .properties
                .insert("motd".to_string(), "Staged".to_string());
            pending
                .mserve
                .insert("ram".to_string(), serde_json::json!(8.0));
            Ok(())
        })
        .unwrap();

        restore_backup_contents(dir.path(), backup.path()).unwrap();
        let pending = read_pending_settings(dir.path()).unwrap();
        assert!(pending.properties.is_empty());
        assert_eq!(pending.mserve.len(), 1);
    }

    #[test]
    fn restoring_a_config_file_drops_what_was_staged_for_it() {
        use crate::app::support::{read_pending_settings, update_pending_settings};
        let dir = tempfile::tempdir().unwrap();
        let backup = tempfile::tempdir().unwrap();
        write_file(&dir.path().join("bukkit.yml"), "now: 1\n");
        write_file(&backup.path().join("bukkit.yml"), "then: 1\n");
        update_pending_settings(dir.path(), |pending| {
            pending.stage_text_file(
                "bukkit.yml",
                Some("now: 1\n"),
                None,
                "staged: 1\n".to_string(),
            );
            // Not in the backup: stays staged.
            pending.stage_text_file("help.yml", Some("a"), None, "b".to_string());
            Ok(())
        })
        .unwrap();

        restore_backup_contents(dir.path(), backup.path()).unwrap();

        let pending = read_pending_settings(dir.path()).unwrap();
        assert_eq!(pending.files.keys().collect::<Vec<_>>(), ["help.yml"]);
    }
}
