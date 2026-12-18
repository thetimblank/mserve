//! Server and backup fixtures the backup tests share.

use super::*;
use std::fs;
use std::path::{Path, PathBuf};

pub(super) const HOUR_MILLIS: i64 = 60 * 60 * 1000;
pub(super) const DAY_MILLIS: i64 = 24 * HOUR_MILLIS;

pub(super) fn write_mserve_json(directory: &Path, extra: serde_json::Value) {
    let mut base = serde_json::json!({
        "id": "srv-test",
        "file": "server.jar",
        "ram": 4.0,
        "storage_limit": 200,
    });
    base.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    fs::write(
        directory.join("mserve.json"),
        serde_json::to_vec_pretty(&base).unwrap(),
    )
    .unwrap();
}

pub(super) fn make_backup_at(
    directory: &Path,
    name: &str,
    created: chrono::DateTime<chrono::Local>,
    locked: bool,
) -> PathBuf {
    let backup_dir = directory.join(".backups").join(name);
    fs::create_dir_all(&backup_dir).unwrap();
    fs::write(backup_dir.join("payload.bin"), vec![0_u8; 16]).unwrap();

    let metadata = BackupSnapshotMetadata {
        created_at: created.to_rfc3339(),
        size: 16,
        locked,
        ..BackupSnapshotMetadata::default()
    };
    write_backup_metadata(&backup_dir, &metadata).unwrap();
    backup_dir
}

pub(super) fn make_backup(directory: &Path, name: &str, age_millis: i64, locked: bool) -> PathBuf {
    let created = chrono::Local::now() - chrono::Duration::milliseconds(age_millis);
    make_backup_at(directory, name, created, locked)
}

pub(super) fn write_file(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}
