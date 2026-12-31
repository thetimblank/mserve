use super::super::support::{
    AutoBackupClaim, RestoreClaim, claim_restore, enforce_backup_retention, ensure_not_proxy,
    is_backup_slot_taken, is_booting, is_incomplete_backup, is_restoring, refuse_while_quitting,
    restore_backup_contents, server_key, set_backup_locked, skipped_restore_worlds,
    snapshot_before_restore, snapshot_then_retain, try_claim_auto_backup,
};
use super::super::{
    CreateBackupResult, RestoreBackupPayload, RestoreBackupResult, RuntimeState, ServerRuntime,
    SetBackupLockedPayload,
};
use super::run_blocking;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::State;

type Processes = Arc<Mutex<HashMap<String, ServerRuntime>>>;

const BACKUP_BEING_RESTORED: &str =
    "A backup is being restored for this server. Try again when it's done.";
const BACKUP_SLOT_TAKEN: &str =
    "A backup of this server is being created or deleted. Try again when it's done.";
const SERVER_STARTING: &str = "The server is starting, so its worlds can't be copied right now. Try again when it's online or stopped.";

/// The server folder a command that creates or changes a backup works on.
/// Proxies are refused, they have no backups.
fn resolve_server_with_backups(directory: &str) -> Result<PathBuf, String> {
    let server_directory = PathBuf::from(directory.trim());
    if !server_directory.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }
    ensure_not_proxy(&server_directory)?;
    Ok(server_directory)
}

/// Validates that `backup_directory` really is a backup of `server_directory`
/// (i.e. a folder directly inside its `.backups` root, like the ones
/// `scan_backup_dirs` lists) and returns the canonical path. The root itself,
/// folders nested inside a backup, and links (symlinks or Windows junctions)
/// are rejected. The server folder or `.backups` may itself be a link.
fn resolve_backup_inside_root(
    server_directory: &Path,
    backup_directory: &str,
) -> Result<PathBuf, String> {
    let backup_path = Path::new(backup_directory.trim());
    if !backup_path.is_dir() {
        return Err("Backup directory does not exist.".to_string());
    }

    // Resolve the folder the backup sits in, not the backup itself: resolving
    // a link would check (and then act on) its target instead.
    let backup_root =
        dunce::canonicalize(server_directory.join(".backups")).map_err(|err| err.to_string())?;
    let entry = match (backup_path.parent(), backup_path.file_name()) {
        (Some(parent), Some(name))
            if dunce::canonicalize(parent).is_ok_and(|parent| parent == backup_root) =>
        {
            backup_root.join(name)
        }
        _ => {
            return Err("Backup path is not a backup in the server backup directory.".to_string());
        }
    };
    if entry.is_symlink() {
        return Err(
            "This backup is a link to another folder, so mserve won't use or change it."
                .to_string(),
        );
    }

    if is_incomplete_backup(&entry) {
        return Err(
            "This backup was cut off while it was being made, so it can't be used.".to_string(),
        );
    }

    dunce::canonicalize(&entry).map_err(|err| err.to_string())
}

#[tauri::command]
pub(in crate::app) async fn create_server_backup(
    directory: String,
    name: Option<String>,
    reason: Option<String>,
    state: State<'_, RuntimeState>,
) -> Result<CreateBackupResult, String> {
    let processes = state.processes.clone();
    run_blocking(move || create_backup(&processes, &directory, name, reason)).await
}

fn create_backup(
    processes: &Processes,
    directory: &str,
    name: Option<String>,
    reason: Option<String>,
) -> Result<CreateBackupResult, String> {
    let server_directory = resolve_server_with_backups(directory)?;
    let _claim = claim_backup_slot(directory)?;
    // After the claim, see `is_booting`.
    if is_booting(processes, &server_key(directory)) {
        return Err(SERVER_STARTING.to_string());
    }

    let reason = reason.unwrap_or_else(|| "manual".to_string());
    let (backup, deleted_backups_count) =
        snapshot_then_retain(&server_directory, name, &reason, &[])?;

    Ok(CreateBackupResult {
        backup,
        deleted_backups_count,
    })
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
        let _claim = claim_backup_slot(&directory)?;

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
    // A quit mustn't cut a restore off half way, so none begins during one.
    refuse_while_quitting(&state.processes)?;
    let key = server_key(directory);
    if processes
        .get(&key)
        .is_some_and(|runtime| runtime.state.is_active())
    {
        return Err("Stop the server before restoring a backup.".to_string());
    }
    // Claim first, then check. `claim_backup_slot` and `run_auto_backup` do
    // the same with the two swapped, so when both start at once, at least one
    // of them sees the other.
    let claim = claim_restore(key.clone())?;
    if is_backup_slot_taken(&key) {
        return Err(BACKUP_SLOT_TAKEN.to_string());
    }
    Ok(claim)
}

/// Creating, deleting and trimming backups take the server's backup slot: each
/// is refused while another of them, an automatic backup or a restore runs, and
/// none of those (or a start) goes ahead until the claim is dropped.
fn claim_backup_slot(directory: &str) -> Result<AutoBackupClaim, String> {
    let claim = try_claim_auto_backup(directory).ok_or(BACKUP_SLOT_TAKEN)?;
    if is_restoring(&server_key(directory)) {
        return Err(BACKUP_BEING_RESTORED.to_string());
    }
    Ok(claim)
}

#[tauri::command]
pub(in crate::app) async fn restore_server_backup(
    payload: RestoreBackupPayload,
    state: State<'_, RuntimeState>,
) -> Result<RestoreBackupResult, String> {
    let claim = claim_stopped_server(&state, &payload.directory)?;

    run_blocking(move || {
        let _claim = claim;
        let server_directory = resolve_server_with_backups(&payload.directory)?;

        let selected_backup =
            resolve_backup_inside_root(&server_directory, &payload.backup_directory)?;

        let skipped_worlds = skipped_restore_worlds(&server_directory, &selected_backup)?;

        // Safety net: snapshot the current state before overwriting it (skipped
        // when nothing the restore replaces exists).
        let (snapshot, deleted_backups_count) =
            snapshot_before_restore(&server_directory, &selected_backup)?;

        restore_backup_contents(&server_directory, &selected_backup)?;

        Ok(RestoreBackupResult {
            deleted_backups_count,
            snapshot_created: snapshot.is_some(),
            skipped_worlds,
        })
    })
    .await
}

#[tauri::command]
pub(in crate::app) async fn delete_server_backup(
    payload: RestoreBackupPayload,
) -> Result<(), String> {
    run_blocking(move || {
        let server_directory = resolve_server_with_backups(&payload.directory)?;
        let _claim = claim_backup_slot(&payload.directory)?;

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
        let server_directory = resolve_server_with_backups(&payload.directory)?;

        let selected_backup =
            resolve_backup_inside_root(&server_directory, &payload.backup_directory)?;
        set_backup_locked(&selected_backup, payload.locked)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::commands::new_runtime;
    use crate::app::{LifecycleState, RuntimeServerConfig};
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
    fn rejects_a_backup_that_was_cut_off() {
        let (dir, backup) = server_with_backup("2026-12-12_10.00.00");
        fs::write(backup.join(".mserve-backup-incomplete"), "").unwrap();
        let error = resolve_backup_inside_root(dir.path(), backup.to_str().unwrap()).unwrap_err();
        assert!(error.contains("cut off"), "{error}");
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

    /// A directory link: a junction on Windows (no admin rights needed), a
    /// symlink elsewhere.
    fn link_dir(target: &Path, link: &Path) {
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .args([link, target])
                .output()
                .unwrap()
                .status
                .success()
        );
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    fn delete(server: &Path, backup: &Path) -> Result<(), String> {
        tauri::async_runtime::block_on(delete_server_backup(RestoreBackupPayload {
            directory: server.to_string_lossy().into_owned(),
            backup_directory: backup.to_string_lossy().into_owned(),
        }))
    }

    fn lock(server: &Path, backup: &Path) -> Result<(), String> {
        tauri::async_runtime::block_on(set_server_backup_locked(SetBackupLockedPayload {
            directory: server.to_string_lossy().into_owned(),
            backup_directory: backup.to_string_lossy().into_owned(),
            locked: true,
        }))
    }

    fn is_untouched(backup: &Path) -> bool {
        fs::read_dir(backup).is_ok_and(|mut entries| entries.next().is_none())
    }

    #[test]
    fn delete_is_refused_while_a_restore_runs() {
        let (dir, backup) = server_with_backup("2026-12-12_10.00.00");
        let directory = dir.path().to_str().unwrap();
        let claim = claim_restore(server_key(directory)).unwrap();

        assert_eq!(
            delete(dir.path(), &backup).unwrap_err(),
            "A backup is being restored for this server. Try again when it's done."
        );
        assert!(backup.is_dir());

        // The refused delete must not keep holding the backup slot.
        drop(claim);
        assert!(try_claim_auto_backup(directory).is_some());
    }

    #[test]
    fn delete_is_refused_while_an_automatic_backup_runs() {
        let (dir, backup) = server_with_backup("2026-12-12_10.00.00");
        let _slot = try_claim_auto_backup(dir.path().to_str().unwrap()).unwrap();

        assert_eq!(
            delete(dir.path(), &backup).unwrap_err(),
            "A backup of this server is being created or deleted. Try again when it's done."
        );
        assert!(backup.is_dir());
    }

    #[test]
    fn a_restore_is_refused_while_a_delete_works() {
        let (dir, _backup) = server_with_backup("2026-12-12_10.00.00");
        let directory = dir.path().to_str().unwrap();
        let state = RuntimeState::default();
        let deletion = claim_backup_slot(directory).unwrap();

        assert_eq!(
            claim_stopped_server(&state, directory).err().unwrap(),
            "A backup of this server is being created or deleted. Try again when it's done."
        );
        // The refused restore must not keep blocking starts.
        assert!(!is_restoring(&server_key(directory)));

        drop(deletion);
        assert!(claim_stopped_server(&state, directory).is_ok());
    }

    #[test]
    fn lock_refuses_a_link_and_leaves_its_target_alone() {
        let (dir, target) = server_with_backup("2026-12-12_10.00.00");
        let link = target.with_file_name("linked");
        link_dir(&target, &link);

        // A trailing separator or `.` segment makes the OS follow the link.
        for path in [link.clone(), link.join(""), link.join(".")] {
            assert!(lock(dir.path(), &path).unwrap_err().contains("is a link"));
        }
        assert!(is_untouched(&target));
    }

    #[test]
    fn delete_refuses_a_link_and_leaves_its_target_alone() {
        let (dir, target) = server_with_backup("2026-12-12_10.00.00");
        let link = target.with_file_name("linked");
        link_dir(&target, &link);

        assert!(delete(dir.path(), &link).unwrap_err().contains("is a link"));
        assert!(is_untouched(&target));
        assert!(link.is_dir());
    }

    #[test]
    fn accepts_backups_of_a_server_reached_through_a_link() {
        let (dir, backup) = server_with_backup("2026-12-12_10.00.00");
        let links = tempfile::tempdir().unwrap();
        let server = links.path().join("server");
        link_dir(dir.path(), &server);
        let through_link = server.join(".backups").join("2026-12-12_10.00.00");

        for path in [&through_link, &backup] {
            assert_eq!(
                resolve_backup_inside_root(&server, path.to_str().unwrap()).unwrap(),
                dunce::canonicalize(&backup).unwrap()
            );
        }
    }

    #[test]
    fn accepts_backups_when_the_backup_root_is_a_link() {
        let server = tempfile::tempdir().unwrap();
        let storage = tempfile::tempdir().unwrap();
        let backup = storage.path().join("2026-12-12_10.00.00");
        fs::create_dir(&backup).unwrap();
        link_dir(storage.path(), &server.path().join(".backups"));
        let listed = server.path().join(".backups").join("2026-12-12_10.00.00");

        assert_eq!(
            resolve_backup_inside_root(server.path(), listed.to_str().unwrap()).unwrap(),
            dunce::canonicalize(&backup).unwrap()
        );
    }

    fn proxy_with_backup() -> (tempfile::TempDir, PathBuf) {
        let (dir, backup) = server_with_backup("2026-12-12_10.00.00");
        let config = serde_json::json!({
            "file": "server.jar",
            "provider": {
                "name": "velocity",
                "file": "server.jar",
                "provider_version": "1",
                "minecraft_version": "1.21.4",
                "jdk_versions": [21],
                "supported_telemetry": [],
                "stable": true,
            }
        });
        fs::write(dir.path().join("mserve.json"), config.to_string()).unwrap();
        (dir, backup)
    }

    #[test]
    fn lock_refuses_a_proxy() {
        let (dir, backup) = proxy_with_backup();
        let expected = ensure_not_proxy(dir.path()).unwrap_err();
        assert_eq!(lock(dir.path(), &backup).unwrap_err(), expected);
        assert!(is_untouched(&backup));
    }

    #[test]
    fn delete_refuses_a_proxy() {
        let (dir, backup) = proxy_with_backup();
        let expected = ensure_not_proxy(dir.path()).unwrap_err();
        assert_eq!(delete(dir.path(), &backup).unwrap_err(), expected);
        assert!(backup.is_dir());
    }

    /// A server folder with one world and two backups, limited to one backup.
    fn server_over_its_backup_limit() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let (dir, older) = server_with_backup("2026-12-01_10.00.00");
        let newer = older.with_file_name("2026-12-02_10.00.00");
        fs::create_dir(&newer).unwrap();
        for (backup, day) in [(&older, "01"), (&newer, "02")] {
            let metadata = serde_json::json!({
                "created_at": format!("2026-12-{day}T10:00:00+00:00"),
                "size": 1,
            });
            fs::write(backup.join(".mserve-backup.json"), metadata.to_string()).unwrap();
        }
        let config = serde_json::json!({
            "file": "server.jar",
            "backup_policy": "simple",
            "backup_max_count": 1,
        });
        fs::write(dir.path().join("mserve.json"), config.to_string()).unwrap();
        fs::create_dir(dir.path().join("world")).unwrap();
        fs::write(dir.path().join("world").join("level.dat"), "nbt").unwrap();
        (dir, older, newer)
    }

    fn create(server: &Path) -> Result<CreateBackupResult, String> {
        create_backup(&Processes::default(), &server.to_string_lossy(), None, None)
    }

    #[test]
    fn a_manual_backup_is_refused_while_the_server_starts() {
        // BUG-116: a start that claimed the server first no longer looks at the
        // backup slot, so the world would be copied while the server boots.
        let (dir, _older, _newer) = server_over_its_backup_limit();
        let directory = dir.path().to_str().unwrap();
        let key = server_key(directory);
        let mut starting = new_runtime(
            directory.to_string(),
            &key,
            &RuntimeServerConfig::default(),
            "127.0.0.1".to_string(),
            25565,
            1,
            LifecycleState::Starting,
        );
        starting.java_executable = Some("java".to_string());
        let processes = Processes::default();
        processes.lock().unwrap().insert(key.clone(), starting);
        let backups = || fs::read_dir(dir.path().join(".backups")).unwrap().count();

        let refused = create_backup(&processes, directory, None, None);
        assert_eq!(refused.err().unwrap(), SERVER_STARTING);
        assert_eq!(backups(), 2);
        assert!(!is_backup_slot_taken(&key));

        processes.lock().unwrap().remove(&key);
        assert!(create_backup(&processes, directory, None, None).is_ok());
    }

    fn apply_retention(server: &Path) -> Result<usize, String> {
        tauri::async_runtime::block_on(apply_server_backup_retention(
            server.to_string_lossy().into_owned(),
        ))
    }

    #[test]
    fn a_manual_backup_is_refused_while_the_backup_slot_is_taken() {
        // BUG-072: an automatic backup or a delete holds the slot.
        let (dir, older, newer) = server_over_its_backup_limit();
        let _slot = try_claim_auto_backup(dir.path().to_str().unwrap()).unwrap();

        assert_eq!(create(dir.path()).err().unwrap(), BACKUP_SLOT_TAKEN);
        assert!(older.is_dir() && newer.is_dir());
        assert_eq!(
            fs::read_dir(dir.path().join(".backups")).unwrap().count(),
            2
        );
    }

    #[test]
    fn a_manual_backup_is_refused_while_a_restore_runs() {
        // BUG-072: its retention pass would delete the backup being restored.
        let (dir, older, _newer) = server_over_its_backup_limit();
        let _claim = claim_restore(server_key(dir.path().to_str().unwrap())).unwrap();

        assert_eq!(create(dir.path()).err().unwrap(), BACKUP_BEING_RESTORED);
        assert!(older.is_dir());
    }

    #[test]
    fn a_manual_backup_frees_the_slot_when_it_succeeds_and_when_it_fails() {
        let (dir, _older, _newer) = server_over_its_backup_limit();
        let directory = dir.path().to_str().unwrap();

        create(dir.path()).unwrap();
        assert!(!is_backup_slot_taken(&server_key(directory)));

        fs::remove_dir_all(dir.path().join("world")).unwrap();
        assert!(create(dir.path()).is_err());
        assert!(!is_backup_slot_taken(&server_key(directory)));
    }

    #[test]
    fn retention_is_refused_while_a_restore_runs() {
        // BUG-073: the older backup is the one being restored.
        let (dir, older, newer) = server_over_its_backup_limit();
        let claim = claim_restore(server_key(dir.path().to_str().unwrap())).unwrap();

        assert_eq!(
            apply_retention(dir.path()).unwrap_err(),
            BACKUP_BEING_RESTORED
        );
        assert!(older.is_dir() && newer.is_dir());

        drop(claim);
        assert_eq!(apply_retention(dir.path()).unwrap(), 1);
        assert!(!older.exists() && newer.is_dir());
    }

    #[test]
    fn retention_is_refused_while_the_backup_slot_is_taken() {
        let (dir, older, _newer) = server_over_its_backup_limit();
        let _slot = try_claim_auto_backup(dir.path().to_str().unwrap()).unwrap();

        assert_eq!(apply_retention(dir.path()).unwrap_err(), BACKUP_SLOT_TAKEN);
        assert!(older.is_dir());
    }
}
