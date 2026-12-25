mod file_ops;
mod metadata;
mod restore;
mod retention;
mod sources;
#[cfg(test)]
mod test_support;
mod worlds;

use super::super::{ScannedBackup, SkippedWorlds};
use super::{get_runtime_config, path_size_bytes};
use std::fs;
use std::io::{self};
use std::path::{Path, PathBuf};

use super::world_folders::ensure_container_reachable;
pub(in crate::app) use file_ops::*;
pub(in crate::app) use metadata::*;
pub(in crate::app) use restore::*;
pub(in crate::app) use retention::*;
use sources::{
    CONFIG_SCOPE_DIR, CONFIG_SCOPE_FILES, backup_source_paths, holds_only_empty_folders,
    pre_restore_source_paths, sources_size_bytes,
};
use worlds::{
    NestedSource, backup_holds_worlds, current_world_container, ensure_level_is_covered,
    nested_sources, path_in_backup, world_restore_plan,
};

/// Backups are pointless for proxy servers (no worlds, no meaningful state),
/// so every backup entry point rejects them with a clear message.
pub(in crate::app) fn ensure_not_proxy(directory: &Path) -> Result<(), String> {
    let Ok(config) = get_runtime_config(directory) else {
        return Ok(());
    };
    let provider_name = config
        .provider
        .map(|provider| provider.name.trim().to_lowercase())
        .unwrap_or_default();

    if provider_name == "velocity" || provider_name == "bungeecord" {
        return Err(
            "Proxy servers don't store worlds or player data, so backups are disabled.".to_string(),
        );
    }

    Ok(())
}

/// Takes a snapshot, then applies retention with the new snapshot protected, so
/// old backups are only deleted once a good replacement exists. If retention
/// can't make room, the new snapshot is rolled back and the error returned.
/// `extra_protected` backups (e.g. the one being restored) are never deleted.
pub(in crate::app) fn snapshot_then_retain(
    server_directory: &Path,
    name: Option<String>,
    reason: &str,
    extra_protected: &[PathBuf],
) -> Result<(ScannedBackup, usize), String> {
    ensure_backup_fits(server_directory, extra_protected)?;
    let backup = create_backup_snapshot(server_directory, name, reason)?;
    retain_after_snapshot(server_directory, backup, extra_protected)
}

/// The safety snapshot taken before `selected_backup` is restored. It copies
/// the current scope plus everything `restore_backup_contents` will replace,
/// so the restore never deletes anything the snapshot didn't capture. The
/// backup being restored is protected from retention. When none of that exists
/// on disk, or only empty folders do, there is nothing to protect, so no
/// snapshot is taken (`None`).
pub(in crate::app) fn snapshot_before_restore(
    server_directory: &Path,
    selected_backup: &Path,
) -> Result<(Option<ScannedBackup>, usize), String> {
    let config = resolve_backup_config(server_directory)?;
    let writes = world_restore_plan(server_directory, selected_backup)?.writes;
    // The level folders in subfolders: the ones there now, and the ones the
    // restore will replace.
    let mut nested = nested_sources(server_directory);
    nested.extend(writes.iter().filter_map(|write| {
        Some(NestedSource {
            source: write.destination.clone(),
            in_backup: write.safety_path.clone()?,
        })
    }));
    let world_destinations = writes
        .into_iter()
        .map(|write| write.destination)
        .collect::<Vec<PathBuf>>();
    let sources = pre_restore_source_paths(
        server_directory,
        &config.scope,
        selected_backup,
        &world_destinations,
    );
    if holds_only_empty_folders(&sources) {
        return Ok((None, 0));
    }
    let extra_protected = [selected_backup.to_path_buf()];
    // Anything else is copied even at 0 bytes (empty files, or folders the
    // size walk couldn't read), so nothing is deleted uncaptured.
    ensure_sources_fit(
        server_directory,
        &config,
        sources_size_bytes(&sources),
        &extra_protected,
    )?;
    let backup =
        create_snapshot_from_sources(server_directory, &sources, &nested, None, "pre_restore")?;
    let (backup, deleted) = retain_after_snapshot(server_directory, backup, &extra_protected)?;
    Ok((Some(backup), deleted))
}

/// The worlds a restore of `backup` would leave out, to tell the user about.
/// Ask before restoring: the answer depends on the settings it replaces.
pub(in crate::app) fn skipped_restore_worlds(
    server_directory: &Path,
    backup: &Path,
) -> Result<Option<SkippedWorlds>, String> {
    Ok(world_restore_plan(server_directory, backup)?.skipped)
}

/// Applies retention with the just-created `backup` protected, rolling it back
/// if retention can't make room.
fn retain_after_snapshot(
    server_directory: &Path,
    backup: ScannedBackup,
    extra_protected: &[PathBuf],
) -> Result<(ScannedBackup, usize), String> {
    let mut protected = extra_protected.to_vec();
    protected.push(PathBuf::from(&backup.directory));
    match enforce_backup_retention(server_directory, &protected) {
        Ok(deleted) => Ok((backup, deleted)),
        Err(err) => {
            discard_backup(&backup);
            Err(err)
        }
    }
}

/// The scope items actually present inside an existing backup directory.
/// Older backups without metadata are inferred from their layout.
fn detect_backup_contents(
    backup_directory: &Path,
    metadata: Option<&BackupSnapshotMetadata>,
) -> Vec<String> {
    if let Some(metadata) = metadata
        && !metadata.contents.is_empty()
    {
        return metadata.contents.clone();
    }

    let mut contents = vec![];
    if backup_holds_worlds(backup_directory) {
        contents.push("worlds".to_string());
    }
    for dir in ["plugins", "mods"] {
        if backup_directory.join(dir).is_dir() {
            contents.push(dir.to_string());
        }
    }
    let has_configs = CONFIG_SCOPE_FILES
        .iter()
        .any(|file| backup_directory.join(file).is_file())
        || backup_directory.join(CONFIG_SCOPE_DIR).is_dir();
    if has_configs {
        contents.push("configs".to_string());
    }
    contents
}

pub(in crate::app) fn list_backups(directory: &Path) -> Vec<ScannedBackup> {
    let mut backups = scan_backup_dirs(directory)
        .into_iter()
        .map(|backup| ScannedBackup {
            contents: detect_backup_contents(&backup.path, backup.metadata.as_ref()),
            directory: backup.path.to_string_lossy().to_string(),
            created_at: backup.created_at,
            size: backup.size,
            name: backup
                .metadata
                .as_ref()
                .and_then(|value| value.name.clone()),
            reason: backup
                .metadata
                .as_ref()
                .and_then(|value| value.reason.clone()),
            locked: backup.metadata.as_ref().is_some_and(|value| value.locked),
        })
        .collect::<Vec<ScannedBackup>>();

    backups.sort_by(|a, b| {
        parse_created_at_millis(&b.created_at)
            .cmp(&parse_created_at_millis(&a.created_at))
            .then_with(|| b.directory.cmp(&a.directory))
    });
    backups
}

pub(in crate::app) fn create_backup_snapshot(
    directory: &Path,
    name: Option<String>,
    reason: &str,
) -> Result<ScannedBackup, String> {
    let config = resolve_backup_config(directory)?;
    ensure_worlds_reachable(directory, &config.scope)?;
    let sources = backup_source_paths(directory, &config.scope);
    let nested = nested_sources(directory);
    create_snapshot_from_sources(directory, &sources, &nested, name, reason)
}

/// A backup of the worlds fails when the folder they are kept in is missing, or
/// the level is somewhere mserve doesn't copy, rather than succeeding without
/// them.
fn ensure_worlds_reachable(directory: &Path, scope: &[String]) -> Result<(), String> {
    if !scope.iter().any(|item| item == "worlds") {
        return Ok(());
    }
    if let Some(container) = current_world_container(directory) {
        ensure_container_reachable(directory, &container)?;
    }
    ensure_level_is_covered(directory)
}

fn create_snapshot_from_sources(
    directory: &Path,
    sources: &[(String, Vec<PathBuf>)],
    nested: &[NestedSource],
    name: Option<String>,
    reason: &str,
) -> Result<ScannedBackup, String> {
    if sources.is_empty() {
        return Err(
            "Nothing to back up: the selected backup contents are empty for this server."
                .to_string(),
        );
    }

    let backup_root = directory.join(".backups");
    fs::create_dir_all(&backup_root).map_err(|err| err.to_string())?;
    remove_incomplete_backups(&backup_root);

    let now = chrono::Local::now();
    let timestamp = now.format("%Y-%m-%d_%H.%M.%S").to_string();
    let created_at = now.to_rfc3339();
    // `create_dir` (not `_all`) fails on an existing directory, so two backups
    // in the same second get distinct folders instead of merging.
    let mut backup_dir = backup_root.join(&timestamp);
    let mut suffix = 1;
    loop {
        match fs::create_dir(&backup_dir) {
            Ok(()) => break,
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists && suffix < 100 => {
                suffix += 1;
                backup_dir = backup_root.join(format!("{timestamp}-{suffix}"));
            }
            Err(err) => return Err(err.to_string()),
        }
    }

    // A half-copied snapshot must never be listed (or restored) as a backup,
    // also when mserve ends in the middle of the copy.
    let marker = backup_dir.join(INCOMPLETE_MARKER);
    if let Err(err) = fs::write(&marker, b"")
        .map_err(|err| err.to_string())
        .and_then(|()| copy_backup_sources(directory, sources, nested, &backup_dir))
    {
        remove_unfinished_backup(&backup_dir);
        return Err(err);
    }
    // Copied during a seamless-wake run, the configs hold the relay's internal
    // port: the backup keeps the user's values instead.
    if let Err(err) = super::user_values_in_copy(directory, &backup_dir) {
        eprintln!("[Backup] Could not put the user's port settings into the backup: {err}");
    }

    let contents = sources
        .iter()
        .map(|(scope_item, _)| scope_item.clone())
        .collect::<Vec<String>>();
    let size = path_size_bytes(&backup_dir);
    let normalized_name = name
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(std::string::ToString::to_string);

    let metadata = BackupSnapshotMetadata {
        created_at: created_at.clone(),
        size,
        name: normalized_name.clone(),
        reason: Some(reason.to_string()),
        locked: false,
        contents: contents.clone(),
        used_world_container: Some(current_world_container(directory).is_some()),
        level_worlds: nested
            .iter()
            .filter(|level| {
                level.source.is_dir()
                    && sources
                        .iter()
                        .any(|(_, paths)| paths.contains(&level.source))
            })
            .map(|level| level.in_backup.to_string_lossy().replace('\\', "/"))
            .collect(),
    };
    if let Err(err) = write_backup_metadata(&backup_dir, &metadata)
        .and_then(|()| fs::remove_file(&marker).map_err(|err| err.to_string()))
    {
        remove_unfinished_backup(&backup_dir);
        return Err(err);
    }

    Ok(ScannedBackup {
        directory: backup_dir.to_string_lossy().to_string(),
        created_at,
        size,
        name: normalized_name,
        reason: Some(reason.to_string()),
        locked: false,
        contents,
    })
}

fn copy_backup_sources(
    directory: &Path,
    sources: &[(String, Vec<PathBuf>)],
    nested: &[NestedSource],
    backup_dir: &Path,
) -> Result<(), String> {
    for (_, paths) in sources {
        for source in paths {
            let Some(path) = path_in_backup(directory, source, nested) else {
                continue;
            };
            let destination = backup_dir.join(path);
            if source.is_dir() {
                copy_dir_filtered(source, &destination)?;
            } else {
                fs::copy(source, &destination).map_err(|err| err.to_string())?;
            }
        }
    }
    Ok(())
}

/// Removes a backup this process just created (used to roll back when the
/// follow-up retention pass can't make room for it).
pub(in crate::app) fn discard_backup(backup: &ScannedBackup) {
    let _ = fs::remove_dir_all(&backup.directory);
}

#[cfg(test)]
mod characterization_tests;

#[cfg(test)]
mod tests {
    use super::test_support::write_mserve_json;
    use super::*;

    /// A force quit, a crash or a power cut during the copy leaves the folder
    /// with its marker and without metadata, which used to read as an old backup.
    #[test]
    fn a_cut_off_backup_is_not_listed_and_the_next_one_removes_it() {
        let dir = tempfile::tempdir().unwrap();
        write_mserve_json(
            dir.path(),
            serde_json::json!({ "backup_scope": ["configs"], "backup_max_count": 1 }),
        );
        fs::write(dir.path().join("server.properties"), "motd=x\n").unwrap();
        let cut_off = dir.path().join(".backups").join("2026-12-01_10.00.00");
        fs::create_dir_all(cut_off.join("world")).unwrap();
        fs::write(cut_off.join("world").join("level.dat"), b"half").unwrap();
        fs::write(cut_off.join(INCOMPLETE_MARKER), b"").unwrap();

        assert!(list_backups(dir.path()).is_empty());
        // Retention doesn't count it either: nothing of it is kept or deleted.
        assert_eq!(enforce_backup_retention(dir.path(), &[]).unwrap(), 0);
        assert!(cut_off.exists());

        let backup = create_backup_snapshot(dir.path(), None, "manual").unwrap();
        assert!(!cut_off.exists());
        assert!(
            !Path::new(&backup.directory)
                .join(INCOMPLETE_MARKER)
                .exists()
        );
        assert_eq!(list_backups(dir.path()).len(), 1);
    }

    #[test]
    fn same_second_backups_get_distinct_directories() {
        let dir = tempfile::tempdir().unwrap();
        write_mserve_json(
            dir.path(),
            serde_json::json!({ "backup_scope": ["configs"] }),
        );
        fs::write(dir.path().join("server.properties"), "motd=x\n").unwrap();

        let first = create_backup_snapshot(dir.path(), None, "manual").unwrap();
        let second = create_backup_snapshot(dir.path(), None, "manual").unwrap();
        assert_ne!(first.directory, second.directory);
        assert_eq!(list_backups(dir.path()).len(), 2);
    }

    #[test]
    fn detects_contents_of_legacy_backup_layout() {
        let dir = tempfile::tempdir().unwrap();
        let backup = dir.path().join(".backups").join("legacy");
        fs::create_dir_all(backup.join("world")).unwrap();
        fs::write(backup.join("world").join("level.dat"), b"nbt").unwrap();
        fs::create_dir_all(backup.join("plugins")).unwrap();

        let contents = detect_backup_contents(&backup, None);
        assert_eq!(contents, vec!["worlds".to_string(), "plugins".to_string()]);
    }

    #[cfg(windows)]
    #[test]
    fn a_cut_off_backup_that_cannot_be_fully_removed_keeps_its_marker() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().unwrap();
        let cut_off = dir.path().join("cut-off");
        fs::create_dir_all(cut_off.join("world")).unwrap();
        fs::write(cut_off.join(INCOMPLETE_MARKER), b"").unwrap();
        fs::write(cut_off.join("world").join("level.dat"), b"x").unwrap();
        // Shared with no one, so it can't be deleted while open.
        let locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(cut_off.join("world").join("level.dat"))
            .unwrap();

        remove_incomplete_backups(dir.path());

        assert!(is_incomplete_backup(&cut_off));
        drop(locked);
        remove_incomplete_backups(dir.path());
        assert!(!cut_off.exists());
    }
}
