//! The storage limit and retention policy.

use super::metadata::{
    BackupSnapshotMetadata, backup_created_at, is_incomplete_backup, parse_created_at_millis,
    read_backup_metadata,
};
use super::sources::{backup_source_paths, canonicalized_path, sources_size_bytes};
use crate::app::support::{
    DEFAULT_STORAGE_LIMIT_GB, get_runtime_config, normalize_backup_policy, normalize_backup_scope,
    path_size_bytes,
};
use chrono::Datelike;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const STORAGE_LIMIT_MIN_GB: u64 = 1;
const BYTES_PER_GB: u64 = 1024 * 1024 * 1024;
const STORAGE_LIMIT_ERROR_PREFIX: &str = "Backup storage limit exceeded";

// Smart-retention thinning windows: keep everything recent, then thin older
// backups to one per day, then one per week, then one per month.
const SMART_KEEP_ALL_HOURS: i64 = 48;
const SMART_DAILY_DAYS: i64 = 14;
const SMART_WEEKLY_DAYS: i64 = 60;

/// Per-server backup behavior resolved from mserve.json (with defaults for
/// configs written by older versions).
pub(super) struct BackupConfig {
    pub(super) policy: String,
    pub(super) max_count: u32,
    pub(super) max_age_days: u32,
    pub(super) scope: Vec<String>,
    pub(super) storage_limit_bytes: u64,
}

pub(super) fn resolve_backup_config(directory: &Path) -> Result<BackupConfig, String> {
    let config = get_runtime_config(directory)?;
    let limit_gb = u64::from(config.storage_limit.unwrap_or(DEFAULT_STORAGE_LIMIT_GB));

    Ok(BackupConfig {
        policy: normalize_backup_policy(config.backup_policy.as_deref()),
        max_count: config.backup_max_count.unwrap_or(0),
        max_age_days: config.backup_max_age_days.unwrap_or(0),
        scope: normalize_backup_scope(config.backup_scope.as_deref()),
        storage_limit_bytes: limit_gb
            .max(STORAGE_LIMIT_MIN_GB)
            .saturating_mul(BYTES_PER_GB),
    })
}

/// Refuses a new backup up front, before anything is copied, when there's
/// nothing to back up or it can't fit the storage limit even after retention
/// deletes every backup it's allowed to (locked and `protected` ones stay).
pub(in crate::app) fn ensure_backup_fits(
    directory: &Path,
    protected: &[PathBuf],
) -> Result<(), String> {
    let config = resolve_backup_config(directory)?;
    super::ensure_worlds_reachable(directory, &config.scope)?;
    let size = sources_size_bytes(&backup_source_paths(directory, &config.scope));
    if size == 0 {
        return Err("Nothing to back up: the selected backup contents are empty.".to_string());
    }
    ensure_sources_fit(directory, &config, size, protected)
}

/// Refuses a new backup of `size` bytes that can't fit the storage limit even
/// after retention deletes every backup it's allowed to.
pub(super) fn ensure_sources_fit(
    directory: &Path,
    config: &BackupConfig,
    size: u64,
    protected: &[PathBuf],
) -> Result<(), String> {
    if size > config.storage_limit_bytes {
        return Err(format!(
            "{STORAGE_LIMIT_ERROR_PREFIX}: the server contents are larger than the configured storage limit."
        ));
    }

    let entries = collect_backup_entries(directory, protected);
    let kept_size = entries
        .iter()
        .filter(|entry| entry.locked)
        .fold(0_u64, |total, entry| total.saturating_add(entry.size));
    if kept_size.saturating_add(size) > config.storage_limit_bytes {
        return Err(if entries.iter().any(|entry| entry.user_locked) {
            format!(
                "{STORAGE_LIMIT_ERROR_PREFIX}: locked backups occupy the storage budget. Unlock or delete some, or raise the limit."
            )
        } else {
            format!(
                "{STORAGE_LIMIT_ERROR_PREFIX}: no removable backups remain to satisfy the configured storage limit."
            )
        });
    }
    Ok(())
}

/// One backup directory on disk, with its metadata read once.
pub(super) struct ScannedBackupDir {
    pub(super) path: PathBuf,
    pub(super) metadata: Option<BackupSnapshotMetadata>,
    pub(super) created_at: String,
    pub(super) size: u64,
}

/// Every backup directory under `<directory>/.backups`, in no particular order.
pub(super) fn scan_backup_dirs(directory: &Path) -> Vec<ScannedBackupDir> {
    let Ok(dir_entries) = fs::read_dir(directory.join(".backups")) else {
        return vec![];
    };

    dir_entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir() && !is_incomplete_backup(path))
        .map(|path| {
            let metadata = read_backup_metadata(&path);
            let created_at = backup_created_at(&path, metadata.as_ref());
            let size = metadata
                .as_ref()
                .map_or_else(|| path_size_bytes(&path), |value| value.size);
            ScannedBackupDir {
                path,
                metadata,
                created_at,
                size,
            }
        })
        .collect()
}

/// One existing backup, as seen by the retention engine.
struct BackupEntry {
    path: PathBuf,
    created_at_millis: i64,
    size: u64,
    /// Locked by the user, or protected by the caller; never deleted.
    locked: bool,
    /// Locked by the user specifically (drives the storage-limit message).
    user_locked: bool,
}

/// All backups on disk, oldest first. `protected` paths count as locked.
fn collect_backup_entries(directory: &Path, protected: &[PathBuf]) -> Vec<BackupEntry> {
    let protected_canonical = protected
        .iter()
        .filter_map(|path| canonicalized_path(path))
        .collect::<Vec<PathBuf>>();

    let mut entries = scan_backup_dirs(directory)
        .into_iter()
        .map(|backup| {
            let is_protected = canonicalized_path(&backup.path)
                .as_ref()
                .is_some_and(|candidate| protected_canonical.iter().any(|item| item == candidate));
            let user_locked = backup.metadata.as_ref().is_some_and(|value| value.locked);
            BackupEntry {
                created_at_millis: parse_created_at_millis(&backup.created_at),
                size: backup.size,
                locked: is_protected || user_locked,
                user_locked,
                path: backup.path,
            }
        })
        .collect::<Vec<BackupEntry>>();

    entries.sort_by(|a, b| {
        a.created_at_millis
            .cmp(&b.created_at_millis)
            .then_with(|| a.path.cmp(&b.path))
    });
    entries
}

/// The smart policy's thinning bucket for a backup of a given age: everything
/// recent is kept, older backups collapse to one per day, week, then month.
/// Returns `None` while the backup is inside the keep-all window.
pub(super) fn smart_retention_bucket(created_at_millis: i64, now_millis: i64) -> Option<String> {
    let age_millis = now_millis.saturating_sub(created_at_millis);
    if age_millis <= SMART_KEEP_ALL_HOURS * 60 * 60 * 1000 {
        return None;
    }

    let created = chrono::DateTime::from_timestamp_millis(created_at_millis)
        .map(|value| value.with_timezone(&chrono::Local))?;
    let age_days = age_millis / (24 * 60 * 60 * 1000);

    if age_days <= SMART_DAILY_DAYS {
        return Some(format!("day-{}-{:03}", created.year(), created.ordinal()));
    }
    if age_days <= SMART_WEEKLY_DAYS {
        let week = created.iso_week();
        return Some(format!("week-{}-{:02}", week.year(), week.week()));
    }
    Some(format!("month-{}-{:02}", created.year(), created.month()))
}

/// Applies the server's retention settings to its existing backups and deletes
/// what falls out. Locked and `protected` backups are never deleted; callers
/// that just created a backup pass it as protected so it keeps its slot. Fails
/// (deleting nothing) when the storage limit can't be met. Returns the number
/// of deleted backups.
pub(in crate::app) fn enforce_backup_retention(
    directory: &Path,
    protected_backups: &[PathBuf],
) -> Result<usize, String> {
    let config = resolve_backup_config(directory)?;

    let entries = collect_backup_entries(directory, protected_backups);
    let now_millis = chrono::Local::now().timestamp_millis();
    let mut doomed: HashSet<PathBuf> = HashSet::new();

    // 1. Age cap.
    if config.max_age_days > 0 {
        let cutoff = now_millis - i64::from(config.max_age_days) * 24 * 60 * 60 * 1000;
        for entry in &entries {
            if !entry.locked && entry.created_at_millis < cutoff {
                doomed.insert(entry.path.clone());
            }
        }
    }

    // 2. Smart thinning: within each bucket keep only the newest survivor
    //    (iterating newest → oldest keeps the freshest one per bucket).
    if config.policy == "smart" {
        let mut seen_buckets: HashSet<String> = HashSet::new();
        for entry in entries.iter().rev() {
            if doomed.contains(&entry.path) {
                continue;
            }
            let Some(bucket) = smart_retention_bucket(entry.created_at_millis, now_millis) else {
                continue;
            };
            if seen_buckets.contains(&bucket) {
                if !entry.locked {
                    doomed.insert(entry.path.clone());
                }
            } else {
                seen_buckets.insert(bucket);
            }
        }
    }

    // 3. Count cap. Locked backups occupy slots but are never deleted, so the
    //    cap is best-effort.
    if config.max_count > 0 {
        let allowed = config.max_count as usize;
        let mut kept = 0_usize;
        for entry in entries.iter().rev() {
            if doomed.contains(&entry.path) {
                continue;
            }
            if entry.locked {
                kept += 1;
                continue;
            }
            if kept >= allowed {
                doomed.insert(entry.path.clone());
            } else {
                kept += 1;
            }
        }
    }

    // 4. Storage limit: drop the oldest unlocked survivors until it fits.
    let mut surviving_size: u64 = entries
        .iter()
        .filter(|entry| !doomed.contains(&entry.path))
        .fold(0_u64, |total, entry| total.saturating_add(entry.size));

    for entry in &entries {
        if surviving_size <= config.storage_limit_bytes {
            break;
        }
        if entry.locked || doomed.contains(&entry.path) {
            continue;
        }
        doomed.insert(entry.path.clone());
        surviving_size = surviving_size.saturating_sub(entry.size);
    }

    if surviving_size > config.storage_limit_bytes {
        let has_locked = entries.iter().any(|entry| entry.user_locked);
        return Err(if has_locked {
            format!(
                "{STORAGE_LIMIT_ERROR_PREFIX}: locked backups occupy the storage budget. Unlock or delete some, or raise the limit."
            )
        } else {
            format!(
                "{STORAGE_LIMIT_ERROR_PREFIX}: no removable backups remain to satisfy the configured storage limit."
            )
        });
    }

    let mut deleted_count = 0_usize;
    for path in doomed {
        fs::remove_dir_all(&path).map_err(|err| err.to_string())?;
        deleted_count += 1;
    }

    Ok(deleted_count)
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{
        DAY_MILLIS, HOUR_MILLIS, make_backup, make_backup_at, write_mserve_json,
    };
    use super::*;

    #[test]
    fn smart_bucket_keeps_everything_recent() {
        let now = chrono::Local::now().timestamp_millis();
        assert_eq!(smart_retention_bucket(now - HOUR_MILLIS, now), None);
        assert_eq!(
            smart_retention_bucket(now - (SMART_KEEP_ALL_HOURS - 1) * HOUR_MILLIS, now),
            None
        );
        // Older than the keep-all window lands in a daily bucket.
        assert!(
            smart_retention_bucket(now - 3 * DAY_MILLIS, now)
                .is_some_and(|bucket| bucket.starts_with("day-"))
        );
        // Then weekly, then monthly.
        assert!(
            smart_retention_bucket(now - 30 * DAY_MILLIS, now)
                .is_some_and(|bucket| bucket.starts_with("week-"))
        );
        assert!(
            smart_retention_bucket(now - 90 * DAY_MILLIS, now)
                .is_some_and(|bucket| bucket.starts_with("month-"))
        );
    }

    #[test]
    fn count_cap_deletes_oldest_unlocked_first() {
        let dir = tempfile::tempdir().unwrap();
        write_mserve_json(
            dir.path(),
            serde_json::json!({ "backup_policy": "simple", "backup_max_count": 2 }),
        );

        let oldest = make_backup(dir.path(), "a-oldest", 3 * HOUR_MILLIS, false);
        let middle = make_backup(dir.path(), "b-middle", 2 * HOUR_MILLIS, false);
        let newest = make_backup(dir.path(), "c-newest", HOUR_MILLIS, false);

        let deleted = enforce_backup_retention(dir.path(), &[]).unwrap();
        assert_eq!(deleted, 1);
        assert!(!oldest.exists());
        assert!(middle.exists());
        assert!(newest.exists());
    }

    #[test]
    fn locked_backups_survive_every_cap() {
        let dir = tempfile::tempdir().unwrap();
        write_mserve_json(
            dir.path(),
            serde_json::json!({
                "backup_policy": "simple",
                "backup_max_count": 1,
                "backup_max_age_days": 1,
            }),
        );

        let locked_old = make_backup(dir.path(), "a-locked", 10 * DAY_MILLIS, true);
        let unlocked_old = make_backup(dir.path(), "b-unlocked", 9 * DAY_MILLIS, false);
        let newest = make_backup(dir.path(), "c-newest", HOUR_MILLIS, false);

        let deleted = enforce_backup_retention(dir.path(), &[]).unwrap();
        assert_eq!(deleted, 1);
        // The locked backup survives both the age and count caps (the cap is
        // best-effort when locked backups overflow it); the newest unlocked
        // backup claims the single slot.
        assert!(locked_old.exists());
        assert!(!unlocked_old.exists());
        assert!(newest.exists());
    }

    #[test]
    fn smart_policy_thins_same_day_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        write_mserve_json(dir.path(), serde_json::json!({ "backup_policy": "smart" }));

        // Two backups on the same calendar day ~5 days ago collapse to the
        // newer one; recent backups are untouched. Fixed noon timestamps keep
        // both on the same local day regardless of when the test runs.
        let noon_five_days_ago = chrono::Local::now()
            .date_naive()
            .checked_sub_days(chrono::Days::new(5))
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_local_timezone(chrono::Local)
            .unwrap();
        let old_early = make_backup_at(
            dir.path(),
            "a-early",
            noon_five_days_ago - chrono::Duration::hours(2),
            false,
        );
        let old_late = make_backup_at(dir.path(), "b-late", noon_five_days_ago, false);
        let recent_one = make_backup(dir.path(), "c-recent1", 2 * HOUR_MILLIS, false);
        let recent_two = make_backup(dir.path(), "d-recent2", HOUR_MILLIS, false);

        let deleted = enforce_backup_retention(dir.path(), &[]).unwrap();
        assert_eq!(deleted, 1);
        assert!(!old_early.exists());
        assert!(old_late.exists());
        assert!(recent_one.exists());
        assert!(recent_two.exists());
    }

    #[test]
    fn protected_backups_are_treated_as_locked() {
        let dir = tempfile::tempdir().unwrap();
        write_mserve_json(
            dir.path(),
            serde_json::json!({ "backup_policy": "simple", "backup_max_age_days": 1 }),
        );

        let protected = make_backup(dir.path(), "a-protected", 10 * DAY_MILLIS, false);
        let doomed = make_backup(dir.path(), "b-doomed", 10 * DAY_MILLIS, false);

        let deleted =
            enforce_backup_retention(dir.path(), std::slice::from_ref(&protected)).unwrap();
        assert_eq!(deleted, 1);
        assert!(protected.exists());
        assert!(!doomed.exists());
    }
}
