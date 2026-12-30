//! The metadata file inside each backup.

use super::detect_backup_contents;
use crate::app::support::{path_size_bytes, replace_file};
use std::fs;
use std::path::{Path, PathBuf};

pub(super) const BACKUP_METADATA_FILE_NAME: &str = ".mserve-backup.json";
/// In a backup folder from before the first file is copied until the backup is
/// whole. One that still has it was cut off (a force quit, a crash, a power
/// cut): it is never listed or restored, and the next backup removes it.
pub(super) const INCOMPLETE_MARKER: &str = ".mserve-backup-incomplete";

/// Whether this backup folder was cut off while it was being made.
pub(in crate::app) fn is_incomplete_backup(backup_directory: &Path) -> bool {
    backup_directory.join(INCOMPLETE_MARKER).exists()
}

/// Removes the cut-off backups under `backup_root`. Only call while holding the
/// server's backup slot or restore claim, so none of them is still being made.
pub(super) fn remove_incomplete_backups(backup_root: &Path) {
    let Ok(entries) = fs::read_dir(backup_root) else {
        return;
    };
    for entry in entries.flatten() {
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if is_folder && is_incomplete_backup(&entry.path()) {
            remove_unfinished_backup(&entry.path());
        }
    }
}

/// Removes a cut-off or failed backup folder, its marker last: one that can only
/// partly be removed (a locked file, a force quit) still reads as incomplete.
pub(super) fn remove_unfinished_backup(backup_directory: &Path) {
    let Ok(entries) = fs::read_dir(backup_directory) else {
        return;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return;
        };
        if entry.file_name() == INCOMPLETE_MARKER {
            continue;
        }
        let removed = if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            fs::remove_dir_all(entry.path())
        } else {
            fs::remove_file(entry.path())
        };
        if removed.is_err() {
            return;
        }
    }
    let _ = fs::remove_dir_all(backup_directory);
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct BackupSnapshotMetadata {
    pub(super) created_at: String,
    pub(super) size: u64,
    #[serde(default)]
    pub(super) name: Option<String>,
    #[serde(default)]
    pub(super) reason: Option<String>,
    #[serde(default)]
    pub(super) locked: bool,
    #[serde(default)]
    pub(super) contents: Vec<String>,
    /// Whether the server kept its worlds in a world container when the backup
    /// was taken. Unset for backups made before mserve copied containers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) used_world_container: Option<bool>,
    /// The world folders that lie in subfolders (`maps/survival`), as paths
    /// inside the backup.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) level_worlds: Vec<String>,
}

fn backup_metadata_path(backup_directory: &Path) -> PathBuf {
    backup_directory.join(BACKUP_METADATA_FILE_NAME)
}

pub(super) fn read_backup_metadata(backup_directory: &Path) -> Option<BackupSnapshotMetadata> {
    let metadata_path = backup_metadata_path(backup_directory);
    let raw = fs::read_to_string(metadata_path).ok()?;
    serde_json::from_str::<BackupSnapshotMetadata>(&raw).ok()
}

pub(super) fn write_backup_metadata(
    backup_directory: &Path,
    metadata: &BackupSnapshotMetadata,
) -> Result<(), String> {
    let raw = serde_json::to_vec_pretty(metadata).map_err(|err| err.to_string())?;
    replace_file(&backup_metadata_path(backup_directory), &raw).map_err(|err| err.to_string())
}

/// Flips the retention lock on a backup, preserving the rest of its metadata.
/// Backups from older versions without a metadata file get one created.
pub(in crate::app) fn set_backup_locked(
    backup_directory: &Path,
    locked: bool,
) -> Result<(), String> {
    let mut metadata =
        read_backup_metadata(backup_directory).unwrap_or_else(|| BackupSnapshotMetadata {
            created_at: backup_created_at(backup_directory, None),
            size: path_size_bytes(backup_directory),
            contents: detect_backup_contents(backup_directory, None),
            ..BackupSnapshotMetadata::default()
        });
    metadata.locked = locked;
    write_backup_metadata(backup_directory, &metadata)
}

pub(super) fn parse_created_at_millis(created_at: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(created_at).map_or(0, |value| value.timestamp_millis())
}

/// Best-effort creation timestamp: metadata first, filesystem mtime second.
pub(super) fn backup_created_at(
    backup_directory: &Path,
    metadata: Option<&BackupSnapshotMetadata>,
) -> String {
    metadata
        .map(|metadata| metadata.created_at.clone())
        .or_else(|| {
            fs::metadata(backup_directory)
                .ok()
                .and_then(|metadata| metadata.modified().ok())
                .map(|stamp| chrono::DateTime::<chrono::Local>::from(stamp).to_rfc3339())
        })
        .unwrap_or_else(|| chrono::Local::now().to_rfc3339())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::support::testkit::assert_a_refused_write_keeps;

    #[test]
    fn locking_a_backup_never_writes_into_the_existing_metadata() {
        // (BUG-090) A second name for the file shows what an in-place write,
        // which a crash can cut off, would do to it.
        let dir = tempfile::tempdir().unwrap();
        set_backup_locked(dir.path(), false).unwrap();
        let original = dir.path().join("original");
        fs::hard_link(backup_metadata_path(dir.path()), &original).unwrap();
        let before = fs::read(&original).unwrap();

        set_backup_locked(dir.path(), true).unwrap();

        assert!(read_backup_metadata(dir.path()).unwrap().locked);
        assert_eq!(fs::read(&original).unwrap(), before);
    }

    #[test]
    fn a_refused_metadata_write_keeps_the_file() {
        // (BUG-090)
        let dir = tempfile::tempdir().unwrap();
        set_backup_locked(dir.path(), false).unwrap();

        assert_a_refused_write_keeps(&backup_metadata_path(dir.path()), || {
            set_backup_locked(dir.path(), true)
        });
    }
}
