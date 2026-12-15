use super::super::support::{
    RestoreClaim, claim_restore, enforce_backup_retention, ensure_not_proxy,
    is_auto_backup_running, restore_backup_contents, server_key, set_backup_locked,
    snapshot_before_restore, snapshot_then_retain,
};
use super::super::{
    CreateBackupResult, RestoreBackupPayload, RestoreBackupResult, RuntimeState,
    SetBackupLockedPayload,
};
use super::run_blocking;
use std::path::{Path, PathBuf};
use tauri::State;

/// Validates that `backup_directory` really is a backup of `server_directory`
/// (i.e. a folder directly inside its `.backups` root, like the ones
/// `scan_backup_dirs` lists) and returns the canonical path. The root itself
/// and folders nested inside a backup are rejected.
fn resolve_backup_inside_root(
    server_directory: &Path,
    backup_directory: &str,
) -> Result<PathBuf, String> {
    let backup_root = server_directory.join(".backups");
    let backup_path = PathBuf::from(backup_directory.trim());
    if !backup_path.exists() || !backup_path.is_dir() {
        return Err("Backup directory does not exist.".to_string());
    }

    let backup_root_canonical = dunce::canonicalize(&backup_root).map_err(|err| err.to_string())?;
    let selected_canonical = dunce::canonicalize(&backup_path).map_err(|err| err.to_string())?;
    if selected_canonical.parent() != Some(backup_root_canonical.as_path()) {
        return Err("Backup path is not a backup in the server backup directory.".to_string());
    }

    Ok(selected_canonical)
}

#[tauri::command]
pub(in crate::app) async fn create_server_backup(
    directory: String,
    name: Option<String>,
    reason: Option<String>,
) -> Result<CreateBackupResult, String> {
    run_blocking(move || {
        let server_directory = PathBuf::from(directory.trim());
        if !server_directory.exists() || !server_directory.is_dir() {
            return Err("Server directory does not exist.".to_string());
        }
        ensure_not_proxy(&server_directory)?;

        let reason = reason.unwrap_or_else(|| "manual".to_string());
        let (backup, deleted_backups_count) =
            snapshot_then_retain(&server_directory, name, &reason, &[])?;

        Ok(CreateBackupResult {
            backup,
            deleted_backups_count,
        })
    })
    .await
}

/// Re-applies the server's retention settings to its existing backups without
/// creating a new one. Used right after retention settings change so the user
/// sees the effect immediately. Returns the number of deleted backups.
#[tauri::command]
pub(in crate::app) async fn apply_server_backup_retention(
    directory: String,
) -> Result<usize, String> {
    run_blocking(move || {
        let server_directory = PathBuf::from(directory.trim());
        if !server_directory.exists() || !server_directory.is_dir() {
            return Err("Server directory does not exist.".to_string());
        }

        enforce_backup_retention(&server_directory, &[])
    })
    .await
}

/// Restoring rewrites the world folders, so the server's process must be fully
/// down: not running, starting, stopping, adopted, or sleeping (a join would
/// wake it mid-restore). The returned claim blocks every start path until the
/// restore finishes; it's taken under the runtime lock so no start can slip in
/// between the check and the claim.
fn claim_stopped_server(state: &RuntimeState, directory: &str) -> Result<RestoreClaim, String> {
    let processes = state
        .processes
        .lock()
        .map_err(|_| "Runtime lock failed.".to_string())?;
    let key = server_key(directory);
    if processes
        .get(&key)
        .is_some_and(|runtime| runtime.state.is_active())
    {
        return Err("Stop the server before restoring a backup.".to_string());
    }
    if is_auto_backup_running(&key) {
        return Err(
            "An automatic backup of this server is running. Try again when it's done.".to_string(),
        );
    }
    claim_restore(key)
}

#[tauri::command]
pub(in crate::app) async fn restore_server_backup(
    payload: RestoreBackupPayload,
    state: State<'_, RuntimeState>,
) -> Result<RestoreBackupResult, String> {
    let claim = claim_stopped_server(&state, &payload.directory)?;

    run_blocking(move || {
        let _claim = claim;
        let server_directory = PathBuf::from(payload.directory.trim());
        if !server_directory.exists() || !server_directory.is_dir() {
            return Err("Server directory does not exist.".to_string());
        }
        ensure_not_proxy(&server_directory)?;

        let selected_backup =
            resolve_backup_inside_root(&server_directory, &payload.backup_directory)?;

        // Safety net: snapshot the current state before overwriting it (skipped
        // when nothing the restore replaces exists).
        let (snapshot, deleted_backups_count) =
            snapshot_before_restore(&server_directory, &selected_backup)?;

        restore_backup_contents(&server_directory, &selected_backup)?;

        Ok(RestoreBackupResult {
            deleted_backups_count,
            snapshot_created: snapshot.is_some(),
        })
    })
    .await
}

#[tauri::command]
pub(in crate::app) async fn delete_server_backup(
    payload: RestoreBackupPayload,
) -> Result<(), String> {
    run_blocking(move || {
        let server_directory = PathBuf::from(payload.directory.trim());
        if !server_directory.exists() || !server_directory.is_dir() {
            return Err("Server directory does not exist.".to_string());
        }

        let selected_backup =
            resolve_backup_inside_root(&server_directory, &payload.backup_directory)?;
        trash::delete(&selected_backup).map_err(|err| err.to_string())
    })
    .await
}

/// Locks or unlocks a backup. Locked backups are never removed by retention
/// policies or the storage limit.
#[tauri::command]
pub(in crate::app) async fn set_server_backup_locked(
    payload: SetBackupLockedPayload,
) -> Result<(), String> {
    run_blocking(move || {
        let server_directory = PathBuf::from(payload.directory.trim());
        if !server_directory.exists() || !server_directory.is_dir() {
            return Err("Server directory does not exist.".to_string());
        }

        let selected_backup =
            resolve_backup_inside_root(&server_directory, &payload.backup_directory)?;
        set_backup_locked(&selected_backup, payload.locked)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn server_with_backup(name: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let backup = dir.path().join(".backups").join(name);
        fs::create_dir_all(&backup).unwrap();
        (dir, backup)
    }

    #[test]
    fn accepts_a_backup_folder_directly_under_the_backup_root() {
        let (dir, backup) = server_with_backup("2026-12-12_10.00.00");
        let resolved = resolve_backup_inside_root(dir.path(), backup.to_str().unwrap()).unwrap();
        assert_eq!(resolved, dunce::canonicalize(&backup).unwrap());
    }

    #[test]
    fn rejects_the_backup_root_itself() {
        let (dir, _backup) = server_with_backup("2026-12-12_10.00.00");
        let root = dir.path().join(".backups");
        assert!(resolve_backup_inside_root(dir.path(), root.to_str().unwrap()).is_err());
        // A trailing separator or `.` segment must not slip past the check.
        let trailing = format!("{}{}", root.display(), std::path::MAIN_SEPARATOR);
        assert!(resolve_backup_inside_root(dir.path(), &trailing).is_err());
        let dotted = root.join(".");
        assert!(resolve_backup_inside_root(dir.path(), dotted.to_str().unwrap()).is_err());
    }

    #[test]
    fn rejects_a_folder_nested_inside_a_backup() {
        let (dir, backup) = server_with_backup("2026-12-12_10.00.00");
        let nested = backup.join("world");
        fs::create_dir_all(&nested).unwrap();
        assert!(resolve_backup_inside_root(dir.path(), nested.to_str().unwrap()).is_err());
    }

    #[test]
    fn rejects_a_folder_outside_the_backup_root() {
        let (dir, _backup) = server_with_backup("2026-12-12_10.00.00");
        let world = dir.path().join("world");
        fs::create_dir_all(&world).unwrap();
        assert!(resolve_backup_inside_root(dir.path(), world.to_str().unwrap()).is_err());
        assert!(resolve_backup_inside_root(dir.path(), dir.path().to_str().unwrap()).is_err());
    }
}
