//! Characterization tests for `support/backups.rs`: they pin what backup
//! creation, listing, retention, restore and the archive helpers do today, so a
//! later change can't silently alter it.

mod contents;
mod file_ops;
mod nested_level;
mod restore;
mod retention;
mod subfolder_worlds;
mod world_container;

use super::*;
use std::io::Read;

const HOUR_MILLIS: i64 = 60 * 60 * 1000;
const DAY_MILLIS: i64 = 24 * HOUR_MILLIS;
const GB: u64 = 1024 * 1024 * 1024;

fn write_mserve_json(directory: &Path, extra: serde_json::Value) {
    let mut base = serde_json::json!({
        "id": "srv-characterization",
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

fn write_file(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, contents).unwrap();
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

/// A world the scanner recognizes (it has a level.dat).
fn make_world(directory: &Path, name: &str, marker: &str) {
    write_file(&directory.join(name).join("level.dat"), marker);
    write_file(
        &directory.join(name).join("region").join("r.0.0.mca"),
        marker,
    );
}

/// A backup directory with metadata claiming `size` bytes (the retention
/// engine trusts the recorded size, so tests can simulate huge backups).
fn make_backup(directory: &Path, name: &str, age_millis: i64, size: u64, locked: bool) -> PathBuf {
    let backup_dir = directory.join(".backups").join(name);
    fs::create_dir_all(&backup_dir).unwrap();
    fs::write(backup_dir.join("payload.bin"), b"x").unwrap();
    let created = chrono::Local::now() - chrono::Duration::milliseconds(age_millis);
    write_backup_metadata(
        &backup_dir,
        &BackupSnapshotMetadata {
            created_at: created.to_rfc3339(),
            size,
            locked,
            ..BackupSnapshotMetadata::default()
        },
    )
    .unwrap();
    backup_dir
}

fn provider_json(name: &str) -> serde_json::Value {
    serde_json::json!({
        "provider": {
            "name": name,
            "file": "server.jar",
            "provider_version": "1",
            "minecraft_version": "1.21.4",
            "jdk_versions": [21],
            "supported_telemetry": [],
            "stable": true,
        }
    })
}
