//! Server contents crossing the IPC boundary: items, backups, storage.

use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ToggleItemPayload {
    pub(super) directory: String,
    pub(super) item_type: String,
    pub(super) file: String,
    pub(super) activate: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ItemActionPayload {
    pub(super) directory: String,
    pub(super) item_type: String,
    pub(super) file: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RestoreBackupPayload {
    pub(super) directory: String,
    pub(super) backup_directory: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SetBackupLockedPayload {
    pub(super) directory: String,
    pub(super) backup_directory: String,
    pub(super) locked: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct UploadItemPayload {
    pub(super) directory: String,
    pub(super) item_type: String,
    pub(super) source_path: String,
}

/// What an upload would install: the item names it creates at the target
/// root, and which of them already exist there and would be replaced.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) struct UploadPreview {
    pub(super) names: Vec<String>,
    pub(super) replaces: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ExportWorldResult {
    pub(super) path: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ScannedPlugin {
    pub(super) name: Option<String>,
    pub(super) file: String,
    pub(super) url: Option<String>,
    pub(super) size: Option<u64>,
    pub(super) activated: bool,
    /// Catalog the item was installed from (`"modrinth"`), from the provenance
    /// sidecar. `None` = added by hand.
    pub(super) source: Option<String>,
    /// When the item landed in the server folder, in ms since the Unix epoch.
    pub(super) added_at: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ScannedWorld {
    pub(super) name: Option<String>,
    pub(super) file: String,
    /// Where the world is on disk. Active worlds follow the server's world
    /// container, so the frontend can't build this path itself.
    pub(super) path: String,
    pub(super) size: Option<u64>,
    pub(super) activated: bool,
    pub(super) added_at: Option<u64>,
    /// A world in a subfolder that backups leave out.
    pub(super) not_backed_up: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ScannedDatapack {
    pub(super) name: Option<String>,
    pub(super) file: String,
    /// Where the datapack is on disk. The active folder follows `level-name`,
    /// so the frontend can't build this path itself.
    pub(super) path: String,
    pub(super) url: Option<String>,
    pub(super) size: Option<u64>,
    pub(super) activated: bool,
    pub(super) source: Option<String>,
    pub(super) added_at: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ServerScanResult {
    pub(super) plugins: Vec<ScannedPlugin>,
    pub(super) mods: Vec<ScannedPlugin>,
    pub(super) worlds: Vec<ScannedWorld>,
    pub(super) datapacks: Vec<ScannedDatapack>,
    pub(super) backups: Vec<ScannedBackup>,
    pub(super) worlds_size_bytes: u64,
    pub(super) backups_size_bytes: u64,
    pub(super) unbacked_worlds: UnbackedWorlds,
}

/// Worlds in subfolders that a backup of the worlds leaves out.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct UnbackedWorlds {
    /// Worlds, and folders ending in `/` that look like copies and hold some.
    pub(super) folders: Vec<String>,
    /// The search gave up early, so there may be more.
    pub(super) incomplete: bool,
}

/// Disk-usage rollup for one server directory, batched for the dashboard.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ServerStorageInfo {
    pub(super) directory: String,
    pub(super) total_bytes: u64,
    pub(super) worlds_bytes: u64,
    pub(super) backups_bytes: u64,
}

/// Size and free space of the disk (volume) that holds a path.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DiskSpaceInfo {
    pub(super) total_bytes: u64,
    pub(super) available_bytes: u64,
    /// Where the disk is mounted, e.g. `C:\` on Windows or `/home` on Linux.
    pub(super) mount_point: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ScannedBackup {
    pub(super) directory: String,
    pub(super) created_at: String,
    pub(super) size: u64,
    /// User-given label for manual backups.
    pub(super) name: Option<String>,
    /// Why the backup was created: "manual" | "on_start" | "on_close" |
    /// "interval" | "pre_restore" (absent on backups from older versions).
    pub(super) reason: Option<String>,
    /// Locked backups are never removed by retention or storage limits.
    pub(super) locked: bool,
    /// The scopes captured in this backup ("worlds", "plugins", "mods", "configs").
    pub(super) contents: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CreateBackupResult {
    pub(super) backup: ScannedBackup,
    pub(super) deleted_backups_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RestoreBackupResult {
    pub(super) deleted_backups_count: usize,
    /// False when nothing the restore replaces held any data, so no safety
    /// snapshot was taken.
    pub(super) snapshot_created: bool,
    /// Set when the restore left some of the backup's worlds out.
    pub(super) skipped_worlds: Option<SkippedWorlds>,
}

/// Worlds a restore didn't write, because the folder they belong in is outside
/// the server folder and they may be another server's.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SkippedWorlds {
    pub(super) names: Vec<String>,
    /// The folder inside the backup that holds them.
    pub(super) folder: String,
}
