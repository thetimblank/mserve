//! The metadata file inside each backup.

use super::detect_backup_contents;
use crate::app::support::path_size_bytes;
use std::fs;
use std::path::{Path, PathBuf};

pub(super) const BACKUP_METADATA_FILE_NAME: &str = ".mserve-backup.json";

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
    fs::write(backup_metadata_path(backup_directory), raw).map_err(|err| err.to_string())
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
