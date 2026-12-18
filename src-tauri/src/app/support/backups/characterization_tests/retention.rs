//! The storage limit and retention policy.

use super::*;
use crate::app::support::DEFAULT_STORAGE_LIMIT_GB;
use chrono::Datelike;

#[test]
fn ensure_backup_fits_refuses_an_empty_scope() {
    // A backup of nothing is refused. A restore skips its safety snapshot in
    // that case instead of being refused (BUG-007).
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(dir.path(), serde_json::json!({}));
    assert_eq!(
        ensure_backup_fits(dir.path(), &[]).unwrap_err(),
        "Nothing to back up: the selected backup contents are empty."
    );
}

#[test]
fn ensure_backup_fits_counts_locked_and_protected_backups() {
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(dir.path(), serde_json::json!({ "storage_limit": 1 }));
    make_world(dir.path(), "world", "w");
    assert!(ensure_backup_fits(dir.path(), &[]).is_ok());

    // Unlocked backups can be deleted to make room, so they don't block.
    make_backup(dir.path(), "unlocked", HOUR_MILLIS, 2 * GB, false);
    assert!(ensure_backup_fits(dir.path(), &[]).is_ok());

    // A protected (e.g. being-restored) backup that fills the budget blocks,
    // with the "no removable backups" message.
    let protected = dir.path().join(".backups").join("unlocked");
    assert_eq!(
        ensure_backup_fits(dir.path(), &[protected]).unwrap_err(),
        "Backup storage limit exceeded: no removable backups remain to satisfy the configured storage limit."
    );

    // A user-locked one gets the "locked backups" message.
    make_backup(dir.path(), "locked", HOUR_MILLIS, GB, true);
    assert_eq!(
        ensure_backup_fits(dir.path(), &[]).unwrap_err(),
        "Backup storage limit exceeded: locked backups occupy the storage budget. Unlock or delete some, or raise the limit."
    );
}

#[test]
fn storage_limit_of_zero_is_raised_to_one_gb() {
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(dir.path(), serde_json::json!({ "storage_limit": 0 }));
    let config = resolve_backup_config(dir.path()).unwrap();
    assert_eq!(config.storage_limit_bytes, GB);

    write_mserve_json(dir.path(), serde_json::json!({ "storage_limit": null }));
    let config = resolve_backup_config(dir.path()).unwrap();
    assert_eq!(
        config.storage_limit_bytes,
        u64::from(DEFAULT_STORAGE_LIMIT_GB) * GB
    );
    assert_eq!(config.policy, "smart");
    assert_eq!(config.scope, vec!["worlds"]);
    assert_eq!(config.max_count, 0);
    assert_eq!(config.max_age_days, 0);
}

#[test]
fn retention_without_caps_deletes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(dir.path(), serde_json::json!({ "backup_policy": "simple" }));
    for index in 0..5 {
        make_backup(
            dir.path(),
            &format!("b{index}"),
            (index + 1) * DAY_MILLIS * 30,
            1,
            false,
        );
    }
    assert_eq!(enforce_backup_retention(dir.path(), &[]).unwrap(), 0);
    assert_eq!(list_backups(dir.path()).len(), 5);
}

#[test]
fn retention_storage_limit_drops_oldest_unlocked_until_it_fits() {
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(
        dir.path(),
        serde_json::json!({ "backup_policy": "simple", "storage_limit": 1 }),
    );
    let oldest = make_backup(dir.path(), "a", 3 * HOUR_MILLIS, GB / 2, false);
    let locked = make_backup(dir.path(), "b", 2 * HOUR_MILLIS, GB / 2, true);
    let newest = make_backup(dir.path(), "c", HOUR_MILLIS, GB / 2, false);

    assert_eq!(enforce_backup_retention(dir.path(), &[]).unwrap(), 1);
    assert!(!oldest.exists());
    assert!(locked.exists());
    assert!(newest.exists());
}

#[test]
fn retention_fails_without_deleting_when_locked_backups_exceed_limit() {
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(
        dir.path(),
        serde_json::json!({ "backup_policy": "simple", "storage_limit": 1, "backup_max_count": 1 }),
    );
    let locked = make_backup(dir.path(), "a", 3 * HOUR_MILLIS, 2 * GB, true);
    let doomed_by_count = make_backup(dir.path(), "b", 2 * HOUR_MILLIS, 1, false);

    assert_eq!(
        enforce_backup_retention(dir.path(), &[]).unwrap_err(),
        "Backup storage limit exceeded: locked backups occupy the storage budget. Unlock or delete some, or raise the limit."
    );
    // Nothing is deleted when the limit can't be met, not even the count-capped one.
    assert!(locked.exists());
    assert!(doomed_by_count.exists());
}

#[test]
fn retention_age_cap_spares_locked_and_recent() {
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(
        dir.path(),
        serde_json::json!({ "backup_policy": "simple", "backup_max_age_days": 7 }),
    );
    let old = make_backup(dir.path(), "old", 8 * DAY_MILLIS, 1, false);
    let old_locked = make_backup(dir.path(), "old-locked", 30 * DAY_MILLIS, 1, true);
    let fresh = make_backup(dir.path(), "fresh", 6 * DAY_MILLIS, 1, false);

    assert_eq!(enforce_backup_retention(dir.path(), &[]).unwrap(), 1);
    assert!(!old.exists());
    assert!(old_locked.exists());
    assert!(fresh.exists());
}

#[test]
fn retention_treats_backups_without_a_date_as_oldest() {
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(
        dir.path(),
        serde_json::json!({ "backup_policy": "simple", "backup_max_count": 1 }),
    );
    let undated = dir.path().join(".backups").join("z-undated");
    fs::create_dir_all(&undated).unwrap();
    write_backup_metadata(
        &undated,
        &BackupSnapshotMetadata {
            created_at: "garbage".into(),
            size: 1,
            ..BackupSnapshotMetadata::default()
        },
    )
    .unwrap();
    let dated = make_backup(dir.path(), "a-dated", 100 * DAY_MILLIS, 1, false);

    assert_eq!(enforce_backup_retention(dir.path(), &[]).unwrap(), 1);
    assert!(!undated.exists());
    assert!(dated.exists());
}

#[test]
fn retention_requires_mserve_json() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        enforce_backup_retention(dir.path(), &[]).unwrap_err(),
        "mserve.json not found in server directory."
    );
}

#[test]
fn smart_buckets_use_day_week_and_month_keys() {
    let now = chrono::Local::now().timestamp_millis();
    let exactly_48h = now - 48 * HOUR_MILLIS;
    assert_eq!(smart_retention_bucket(exactly_48h, now), None);

    let created = chrono::DateTime::from_timestamp_millis(now - 10 * DAY_MILLIS)
        .unwrap()
        .with_timezone(&chrono::Local);
    assert_eq!(
        smart_retention_bucket(now - 10 * DAY_MILLIS, now),
        Some(format!("day-{}-{:03}", created.year(), created.ordinal()))
    );

    let created = chrono::DateTime::from_timestamp_millis(now - 40 * DAY_MILLIS)
        .unwrap()
        .with_timezone(&chrono::Local);
    let week = created.iso_week();
    assert_eq!(
        smart_retention_bucket(now - 40 * DAY_MILLIS, now),
        Some(format!("week-{}-{:02}", week.year(), week.week()))
    );

    let created = chrono::DateTime::from_timestamp_millis(now - 400 * DAY_MILLIS)
        .unwrap()
        .with_timezone(&chrono::Local);
    assert_eq!(
        smart_retention_bucket(now - 400 * DAY_MILLIS, now),
        Some(format!("month-{}-{:02}", created.year(), created.month()))
    );
    // A backup "from the future" is inside the keep-all window.
    assert_eq!(smart_retention_bucket(now + DAY_MILLIS, now), None);
}

#[test]
fn snapshot_then_retain_protects_the_new_backup() {
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(
        dir.path(),
        serde_json::json!({ "backup_policy": "simple", "backup_max_count": 1 }),
    );
    make_world(dir.path(), "world", "w");
    let old = make_backup(dir.path(), "old", DAY_MILLIS, 1, false);

    let (backup, deleted) = snapshot_then_retain(dir.path(), None, "manual", &[]).unwrap();
    assert_eq!(deleted, 1);
    assert!(!old.exists());
    assert!(PathBuf::from(&backup.directory).exists());
}

#[test]
fn snapshot_then_retain_keeps_extra_protected_backups() {
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(
        dir.path(),
        serde_json::json!({ "backup_policy": "simple", "backup_max_count": 1 }),
    );
    make_world(dir.path(), "world", "w");
    let restoring = make_backup(dir.path(), "restoring", DAY_MILLIS, 1, false);

    let (_, deleted) = snapshot_then_retain(
        dir.path(),
        None,
        "pre_restore",
        std::slice::from_ref(&restoring),
    )
    .unwrap();
    assert_eq!(deleted, 0);
    assert!(restoring.exists());
    assert_eq!(list_backups(dir.path()).len(), 2);
}

#[test]
fn snapshot_then_retain_creates_nothing_when_scope_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(dir.path(), serde_json::json!({}));
    assert!(snapshot_then_retain(dir.path(), None, "manual", &[]).is_err());
    assert!(list_backups(dir.path()).is_empty());
}

#[test]
fn discard_backup_removes_the_directory() {
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(dir.path(), serde_json::json!({}));
    make_world(dir.path(), "world", "w");
    let backup = create_backup_snapshot(dir.path(), None, "manual").unwrap();
    discard_backup(&backup);
    assert!(!PathBuf::from(&backup.directory).exists());
    // Discarding again is a silent no-op.
    discard_backup(&backup);
}
