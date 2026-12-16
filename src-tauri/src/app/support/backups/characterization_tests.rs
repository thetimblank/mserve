//! Characterization tests for `support/backups.rs`: they pin what backup
//! creation, listing, retention, restore and the archive helpers do today, so a
//! later change can't silently alter it. Tests ending in
//! `_current_behaviour_possible_bug` pin behaviour recorded in
//! docs/quality/BUGS.md; flip them when fixing it.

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

// ---------------------------------------------------------------------------
// ensure_not_proxy
// ---------------------------------------------------------------------------

#[test]
fn ensure_not_proxy_rejects_velocity_and_bungeecord_case_insensitively() {
    for name in ["velocity", " Velocity ", "BUNGEECORD"] {
        let dir = tempfile::tempdir().unwrap();
        write_mserve_json(dir.path(), provider_json(name));
        assert_eq!(
            ensure_not_proxy(dir.path()).unwrap_err(),
            "Proxy servers don't store worlds or player data, so backups are disabled.",
            "{name}"
        );
    }
}

#[test]
fn ensure_not_proxy_allows_game_servers_waterfall_and_unreadable_configs() {
    for name in ["paper", "vanilla", "waterfall"] {
        let dir = tempfile::tempdir().unwrap();
        write_mserve_json(dir.path(), provider_json(name));
        assert!(ensure_not_proxy(dir.path()).is_ok(), "{name}");
    }
    // No provider, and no mserve.json at all, are both allowed.
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(dir.path(), serde_json::json!({}));
    assert!(ensure_not_proxy(dir.path()).is_ok());
    let empty = tempfile::tempdir().unwrap();
    assert!(ensure_not_proxy(empty.path()).is_ok());
}

// ---------------------------------------------------------------------------
// claim_restore / is_restoring
// ---------------------------------------------------------------------------

#[test]
fn restore_claim_is_exclusive_and_released_on_drop() {
    let key = "characterization/restore-claim".to_string();
    assert!(!is_restoring(&key));
    let claim = claim_restore(key.clone()).unwrap();
    assert!(is_restoring(&key));
    assert_eq!(
        claim_restore(key.clone()).err().unwrap(),
        "A backup restore is already running for this server."
    );
    drop(claim);
    assert!(!is_restoring(&key));
    assert!(claim_restore(key).is_ok());
}

// ---------------------------------------------------------------------------
// Metadata helpers
// ---------------------------------------------------------------------------

#[test]
fn parse_created_at_millis_returns_zero_for_garbage() {
    assert_eq!(parse_created_at_millis("not a date"), 0);
    assert_eq!(parse_created_at_millis(""), 0);
    assert_eq!(parse_created_at_millis("1970-01-01T00:00:01+00:00"), 1000);
}

#[test]
fn set_backup_locked_keeps_existing_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join("b");
    fs::create_dir_all(&backup).unwrap();
    write_backup_metadata(
        &backup,
        &BackupSnapshotMetadata {
            created_at: "2026-01-02T03:04:05+00:00".to_string(),
            size: 42,
            name: Some("keep me".to_string()),
            reason: Some("manual".to_string()),
            locked: false,
            contents: vec!["configs".to_string()],
        },
    )
    .unwrap();

    set_backup_locked(&backup, true).unwrap();
    let metadata = read_backup_metadata(&backup).unwrap();
    assert!(metadata.locked);
    assert_eq!(metadata.created_at, "2026-01-02T03:04:05+00:00");
    assert_eq!(metadata.size, 42);
    assert_eq!(metadata.name.as_deref(), Some("keep me"));
    assert_eq!(metadata.reason.as_deref(), Some("manual"));
    assert_eq!(metadata.contents, vec!["configs".to_string()]);

    set_backup_locked(&backup, false).unwrap();
    assert!(!read_backup_metadata(&backup).unwrap().locked);
}

#[test]
fn set_backup_locked_creates_metadata_for_legacy_backups() {
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join("legacy");
    make_world(&backup, "world", "abc");
    write_file(&backup.join("server.properties"), "motd=x\n");

    set_backup_locked(&backup, true).unwrap();
    let metadata = read_backup_metadata(&backup).unwrap();
    assert!(metadata.locked);
    assert!(metadata.name.is_none());
    assert!(metadata.reason.is_none());
    assert_eq!(metadata.contents, vec!["worlds", "configs"]);
    // Size is measured before the metadata file is written.
    assert_eq!(metadata.size, 3 + 3 + 7);
    assert!(parse_created_at_millis(&metadata.created_at) > 0);
}

#[test]
fn corrupt_metadata_is_treated_as_missing() {
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join(".backups").join("corrupt");
    fs::create_dir_all(backup.join("plugins")).unwrap();
    fs::write(backup.join(BACKUP_METADATA_FILE_NAME), "{not json").unwrap();

    assert!(read_backup_metadata(&backup).is_none());
    let listed = list_backups(dir.path());
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].contents, vec!["plugins"]);
    assert!(!listed[0].locked);
    assert!(listed[0].name.is_none());
}

// ---------------------------------------------------------------------------
// backup_source_paths / detect_backup_contents
// ---------------------------------------------------------------------------

#[test]
fn source_paths_follow_scope_order_and_skip_empty_items() {
    let dir = tempfile::tempdir().unwrap();
    make_world(dir.path(), "world", "w");
    // Named like a vanilla world: picked up even without level.dat.
    fs::create_dir_all(dir.path().join("world_nether")).unwrap();
    // Not a world: no level.dat and not a known world name.
    fs::create_dir_all(dir.path().join("logs")).unwrap();
    fs::create_dir_all(dir.path().join("plugins")).unwrap();
    write_file(&dir.path().join("server.properties"), "a=b");
    write_file(&dir.path().join("ops.json"), "[]");
    write_file(&dir.path().join("config").join("paper-global.yml"), "x");
    write_file(&dir.path().join("eula.txt"), "eula=true");

    let scope = ["configs", "mods", "plugins", "worlds", "bogus"]
        .map(str::to_string)
        .to_vec();
    let groups = backup_source_paths(dir.path(), &scope);
    let names: Vec<&str> = groups.iter().map(|(item, _)| item.as_str()).collect();
    assert_eq!(names, vec!["configs", "plugins", "worlds"]);

    let configs: Vec<String> = groups[0]
        .1
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    assert_eq!(configs, vec!["server.properties", "ops.json", "config"]);

    let mut worlds: Vec<String> = groups[2]
        .1
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    worlds.sort();
    assert_eq!(worlds, vec!["world", "world_nether"]);
}

#[test]
fn a_world_container_does_not_change_which_worlds_are_backed_up() {
    // Backups copy the root's worlds and restores put them back there. Worlds
    // in a container are not covered, which the scan reports (`backed_up`).
    let dir = tempfile::tempdir().unwrap();
    super::super::testkit::write_server(dir.path(), "paper", "1.21.4", &["--universe", "worlds"]);
    make_world(dir.path(), "old", "o");
    make_world(&dir.path().join("worlds"), "survival", "s");

    let groups = backup_source_paths(dir.path(), &["worlds".to_string()]);

    assert_eq!(
        groups,
        [("worlds".to_string(), vec![dir.path().join("old")])]
    );
}

#[test]
fn inactive_worlds_are_not_backed_up() {
    let dir = tempfile::tempdir().unwrap();
    make_world(&dir.path().join("inactive").join("worlds"), "old", "o");
    assert!(backup_source_paths(dir.path(), &["worlds".to_string()]).is_empty());
}

#[test]
fn detect_contents_prefers_non_empty_metadata() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("mods")).unwrap();
    let with_contents = BackupSnapshotMetadata {
        contents: vec!["plugins".to_string()],
        ..BackupSnapshotMetadata::default()
    };
    assert_eq!(
        detect_backup_contents(dir.path(), Some(&with_contents)),
        vec!["plugins"]
    );
    // Empty metadata contents fall back to the on-disk layout.
    let empty = BackupSnapshotMetadata::default();
    assert_eq!(
        detect_backup_contents(dir.path(), Some(&empty)),
        vec!["mods"]
    );
}

#[test]
fn detect_contents_counts_worlds_by_the_snapshot_rule() {
    // BUG-030: like the snapshot, a default-named world folder counts without
    // a level.dat, and any other folder needs one.
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("survival")).unwrap();
    write_file(&dir.path().join("config").join("x.yml"), "x");
    assert_eq!(detect_backup_contents(dir.path(), None), vec!["configs"]);

    fs::create_dir_all(dir.path().join("world")).unwrap();
    assert_eq!(
        detect_backup_contents(dir.path(), None),
        vec!["worlds", "configs"]
    );
}

// ---------------------------------------------------------------------------
// create_backup_snapshot / list_backups
// ---------------------------------------------------------------------------

#[test]
fn snapshot_copies_scope_and_writes_metadata() {
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(
        dir.path(),
        serde_json::json!({ "backup_scope": ["plugins", "worlds", "configs"] }),
    );
    make_world(dir.path(), "world", "w1");
    write_file(&dir.path().join("world").join("session.lock"), "lock");
    write_file(&dir.path().join("plugins").join("a.jar"), "jar");
    write_file(&dir.path().join("server.properties"), "motd=x\n");
    write_file(&dir.path().join("eula.txt"), "eula=true");

    let backup =
        create_backup_snapshot(dir.path(), Some("  Before update  ".into()), "manual").unwrap();
    let backup_dir = PathBuf::from(&backup.directory);

    // Contents follow the canonical scope order, not the order in mserve.json.
    assert_eq!(backup.contents, vec!["worlds", "plugins", "configs"]);
    assert_eq!(backup.name.as_deref(), Some("Before update"));
    assert_eq!(backup.reason.as_deref(), Some("manual"));
    assert!(!backup.locked);
    assert!(backup_dir.starts_with(dir.path().join(".backups")));

    assert_eq!(read(&backup_dir.join("world").join("level.dat")), "w1");
    assert!(!backup_dir.join("world").join("session.lock").exists());
    assert_eq!(read(&backup_dir.join("plugins").join("a.jar")), "jar");
    assert_eq!(read(&backup_dir.join("server.properties")), "motd=x\n");
    assert!(!backup_dir.join("eula.txt").exists());
    assert!(!backup_dir.join("mserve.json").exists());

    // Size is measured before the metadata file is written.
    assert_eq!(backup.size, 2 + 2 + 3 + 7);
    let metadata = read_backup_metadata(&backup_dir).unwrap();
    assert_eq!(metadata.size, backup.size);
    assert_eq!(metadata.created_at, backup.created_at);
    assert_eq!(metadata.contents, backup.contents);

    // The directory is named after the local time, YYYY-MM-DD_HH.MM.SS.
    let name = backup_dir
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    assert_eq!(name.len(), "2026-12-12_16.20.00".len(), "{name}");
    assert_eq!(&name[10..11], "_");
}

#[test]
fn snapshot_without_scope_backs_up_worlds_only() {
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(dir.path(), serde_json::json!({}));
    make_world(dir.path(), "world", "w");
    write_file(&dir.path().join("plugins").join("a.jar"), "jar");

    let backup = create_backup_snapshot(dir.path(), Some("   ".into()), "on_start").unwrap();
    assert_eq!(backup.contents, vec!["worlds"]);
    assert!(backup.name.is_none());
    assert!(!PathBuf::from(&backup.directory).join("plugins").exists());
}

#[test]
fn snapshot_fails_when_scope_is_empty_or_config_missing() {
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(
        dir.path(),
        serde_json::json!({ "backup_scope": ["plugins"] }),
    );
    assert_eq!(
        create_backup_snapshot(dir.path(), None, "manual").unwrap_err(),
        "Nothing to back up: the selected backup contents are empty for this server."
    );
    assert!(!dir.path().join(".backups").exists());

    let no_config = tempfile::tempdir().unwrap();
    assert_eq!(
        create_backup_snapshot(no_config.path(), None, "manual").unwrap_err(),
        "mserve.json not found in server directory."
    );
}

#[test]
fn list_backups_is_newest_first_with_metadata_fields() {
    let dir = tempfile::tempdir().unwrap();
    let old = make_backup(dir.path(), "old", 2 * HOUR_MILLIS, 5, true);
    let new = make_backup(dir.path(), "new", HOUR_MILLIS, 7, false);
    let mut metadata = read_backup_metadata(&new).unwrap();
    metadata.name = Some("named".into());
    metadata.reason = Some("interval".into());
    write_backup_metadata(&new, &metadata).unwrap();
    // Stray files in .backups are ignored.
    fs::write(dir.path().join(".backups").join("stray.txt"), "x").unwrap();

    let listed = list_backups(dir.path());
    assert_eq!(listed.len(), 2);
    assert_eq!(PathBuf::from(&listed[0].directory), new);
    assert_eq!(listed[0].size, 7);
    assert_eq!(listed[0].name.as_deref(), Some("named"));
    assert_eq!(listed[0].reason.as_deref(), Some("interval"));
    assert!(!listed[0].locked);
    assert_eq!(PathBuf::from(&listed[1].directory), old);
    assert!(listed[1].locked);
    // A metadata-less layout with only payload.bin has no detected contents.
    assert!(listed[1].contents.is_empty());
}

#[test]
fn list_backups_without_backup_folder_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    assert!(list_backups(dir.path()).is_empty());
}

// ---------------------------------------------------------------------------
// ensure_backup_fits
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// enforce_backup_retention
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// snapshot_then_retain / discard_backup
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// restore_backup_contents
// ---------------------------------------------------------------------------

#[test]
fn restore_replaces_worlds_plugins_and_configs() {
    let server = tempfile::tempdir().unwrap();
    make_world(server.path(), "world", "current");
    write_file(&server.path().join("world").join("only-current.txt"), "x");
    make_world(server.path(), "other_world", "untouched");
    write_file(&server.path().join("plugins").join("new.jar"), "new");
    write_file(&server.path().join("server.properties"), "motd=current");
    write_file(&server.path().join("bukkit.yml"), "current");
    write_file(&server.path().join("config").join("only-current.yml"), "x");

    let backup = tempfile::tempdir().unwrap();
    make_world(backup.path(), "world", "backup");
    write_file(&backup.path().join("plugins").join("old.jar"), "old");
    write_file(&backup.path().join("server.properties"), "motd=backup");
    write_file(
        &backup.path().join("config").join("paper-global.yml"),
        "backup",
    );
    write_file(&backup.path().join("eula.txt"), "not restored");

    let restored = restore_backup_contents(server.path(), backup.path()).unwrap();
    assert_eq!(restored, vec!["worlds", "plugins", "configs"]);

    // Worlds and folders are replaced wholesale, not merged.
    assert_eq!(
        read(&server.path().join("world").join("level.dat")),
        "backup"
    );
    assert!(
        !server
            .path()
            .join("world")
            .join("only-current.txt")
            .exists()
    );
    assert!(!server.path().join("plugins").join("new.jar").exists());
    assert_eq!(read(&server.path().join("plugins").join("old.jar")), "old");
    assert!(
        !server
            .path()
            .join("config")
            .join("only-current.yml")
            .exists()
    );
    assert_eq!(
        read(&server.path().join("config").join("paper-global.yml")),
        "backup"
    );
    // Loose config files are overwritten one by one; ones missing from the
    // backup are left alone.
    assert_eq!(
        read(&server.path().join("server.properties")),
        "motd=backup"
    );
    assert_eq!(read(&server.path().join("bukkit.yml")), "current");
    // Worlds not in the backup survive; non-scope files are never restored.
    assert_eq!(
        read(&server.path().join("other_world").join("level.dat")),
        "untouched"
    );
    assert!(!server.path().join("eula.txt").exists());
}

#[test]
fn restore_leaves_plugins_alone_when_the_backup_has_none() {
    let server = tempfile::tempdir().unwrap();
    write_file(&server.path().join("plugins").join("keep.jar"), "keep");
    let backup = tempfile::tempdir().unwrap();
    make_world(backup.path(), "world", "w");

    assert_eq!(
        restore_backup_contents(server.path(), backup.path()).unwrap(),
        vec!["worlds"]
    );
    assert_eq!(
        read(&server.path().join("plugins").join("keep.jar")),
        "keep"
    );
}

#[test]
fn restore_of_an_empty_backup_fails() {
    let server = tempfile::tempdir().unwrap();
    let backup = tempfile::tempdir().unwrap();
    fs::write(backup.path().join("payload.bin"), "x").unwrap();
    assert_eq!(
        restore_backup_contents(server.path(), backup.path()).unwrap_err(),
        "Selected backup has no restorable contents."
    );
}

#[test]
fn world_without_level_dat_is_backed_up_and_restored() {
    // BUG-030: the snapshot picks up `world`/`world_nether`/`world_the_end` by
    // name, and restore accepts the same folders, so such a world comes back
    // even without a level.dat.
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(dir.path(), serde_json::json!({}));
    write_file(
        &dir.path().join("world_nether").join("DIM-1").join("r.mca"),
        "nether",
    );

    let backup = create_backup_snapshot(dir.path(), None, "manual").unwrap();
    let backup_dir = PathBuf::from(&backup.directory);
    assert_eq!(backup.contents, vec!["worlds"]);
    assert!(
        backup_dir
            .join("world_nether")
            .join("DIM-1")
            .join("r.mca")
            .exists()
    );

    fs::remove_dir_all(dir.path().join("world_nether")).unwrap();
    assert_eq!(
        restore_backup_contents(dir.path(), &backup_dir).unwrap(),
        vec!["worlds"]
    );
    assert_eq!(
        read(&dir.path().join("world_nether").join("DIM-1").join("r.mca")),
        "nether"
    );
}

#[test]
fn restore_skips_a_folder_without_level_dat_that_is_not_a_world_name() {
    // The BUG-030 fix shares the snapshot's rule, no looser: any other folder
    // still needs a level.dat to be restored as a world.
    let server = tempfile::tempdir().unwrap();
    let backup = tempfile::tempdir().unwrap();
    write_file(
        &backup
            .path()
            .join("survival")
            .join("region")
            .join("r.0.0.mca"),
        "x",
    );
    assert_eq!(
        restore_backup_contents(server.path(), backup.path()).unwrap_err(),
        "Selected backup has no restorable contents."
    );
    assert!(!server.path().join("survival").exists());
}

// ---------------------------------------------------------------------------
// copy_dir_filtered / move_directory_with_fallback / swap_files
// ---------------------------------------------------------------------------

#[test]
fn copy_dir_filtered_skips_anything_whose_path_contains_session_lock() {
    let source = tempfile::tempdir().unwrap();
    write_file(&source.path().join("a").join("b.txt"), "b");
    write_file(&source.path().join("session.lock"), "lock");
    write_file(&source.path().join("old-session.lock.bak"), "bak");
    write_file(
        &source.path().join("session.lock.d").join("inner.txt"),
        "inner",
    );
    fs::create_dir_all(source.path().join("empty")).unwrap();

    let destination = tempfile::tempdir().unwrap();
    let target = destination.path().join("copy");
    copy_dir_filtered(source.path(), &target).unwrap();

    assert_eq!(read(&target.join("a").join("b.txt")), "b");
    assert!(target.join("empty").is_dir());
    assert!(!target.join("session.lock").exists());
    // Substring match: these are skipped too.
    assert!(!target.join("old-session.lock.bak").exists());
    assert!(!target.join("session.lock.d").exists());
}

#[test]
fn copy_dir_filtered_fails_for_a_missing_source() {
    let dir = tempfile::tempdir().unwrap();
    let err = copy_dir_filtered(&dir.path().join("missing"), &dir.path().join("out")).unwrap_err();
    assert!(err.starts_with("Failed to read "), "{err}");
    // The destination is created before the source is read.
    assert!(dir.path().join("out").is_dir());
}

#[test]
fn move_directory_with_fallback_moves_and_creates_parents() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_file(&src.join("f.txt"), "f");
    let dest = dir.path().join("nested").join("deeper").join("dest");

    move_directory_with_fallback(&src, &dest).unwrap();
    assert!(!src.exists());
    assert_eq!(read(&dest.join("f.txt")), "f");

    // Same path is a no-op.
    move_directory_with_fallback(&dest, &dest).unwrap();
    assert!(dest.join("f.txt").exists());
}

#[test]
fn swap_files_exchanges_contents() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("server.jar");
    let b = dir.path().join("inactive").join("other.jar");
    write_file(&a, "A");
    write_file(&b, "B");

    swap_files(&a, &b).unwrap();
    assert_eq!(read(&a), "B");
    assert_eq!(read(&b), "A");
    // No temp file is left behind.
    let leftovers: Vec<_> = fs::read_dir(dir.path().join("inactive"))
        .unwrap()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".mserve.swap.")
        })
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn swap_files_validates_both_sides() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.jar");
    let b = dir.path().join("b.jar");
    assert!(swap_files(&a, &a).is_ok());
    assert_eq!(
        swap_files(&a, &b).unwrap_err(),
        "Current server jar file does not exist in server directory."
    );
    write_file(&a, "A");
    assert_eq!(
        swap_files(&a, &b).unwrap_err(),
        "Selected jar file does not exist."
    );
    fs::create_dir_all(&b).unwrap();
    assert_eq!(
        swap_files(&a, &b).unwrap_err(),
        "Selected jar file does not exist."
    );
}

// ---------------------------------------------------------------------------
// extract_zip_to_directory / add_path_to_zip
// ---------------------------------------------------------------------------

fn write_zip(path: &Path, entries: &[(&str, Option<&str>)]) {
    let file = fs::File::create(path).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    let options = SimpleFileOptions::default();
    for (name, contents) in entries {
        match contents {
            Some(contents) => {
                writer.start_file(*name, options).unwrap();
                writer.write_all(contents.as_bytes()).unwrap();
            }
            None => writer.add_directory(*name, options).unwrap(),
        }
    }
    writer.finish().unwrap();
}

#[test]
fn extract_zip_writes_files_and_directories() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("a.zip");
    write_zip(
        &archive,
        &[
            ("empty/", None),
            ("level.dat", Some("root")),
            ("region/r.0.0.mca", Some("region")),
        ],
    );
    let out = dir.path().join("out");
    extract_zip_to_directory(&archive, &out).unwrap();
    assert!(out.join("empty").is_dir());
    assert_eq!(read(&out.join("level.dat")), "root");
    assert_eq!(read(&out.join("region").join("r.0.0.mca")), "region");
}

#[test]
fn extract_zip_keeps_a_top_level_folder() {
    // The extractor stays literal; world upload unwraps a single `MyWorld/`
    // folder itself (BUG-017, see `world_zip_items` in commands/items.rs).
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("MyWorld.zip");
    write_zip(&archive, &[("MyWorld/level.dat", Some("nbt"))]);
    let out = dir.path().join("MyWorld");
    extract_zip_to_directory(&archive, &out).unwrap();
    assert!(!out.join("level.dat").exists());
    assert_eq!(read(&out.join("MyWorld").join("level.dat")), "nbt");
}

#[test]
fn extract_zip_rejects_path_traversal_and_non_zips() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("evil.zip");
    write_zip(
        &archive,
        &[("ok.txt", Some("ok")), ("../evil.txt", Some("evil"))],
    );
    let out = dir.path().join("out");
    assert_eq!(
        extract_zip_to_directory(&archive, &out).unwrap_err(),
        "Invalid zip entry path."
    );
    assert!(!dir.path().join("evil.txt").exists());
    // Entries before the bad one were already written.
    assert_eq!(read(&out.join("ok.txt")), "ok");

    let not_zip = dir.path().join("plain.zip");
    fs::write(&not_zip, "not a zip").unwrap();
    assert!(extract_zip_to_directory(&not_zip, &dir.path().join("out2")).is_err());
    assert!(extract_zip_to_directory(&dir.path().join("missing.zip"), &out).is_err());
}

#[test]
fn add_path_to_zip_round_trips_through_extract() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("world");
    write_file(&root.join("level.dat"), "nbt");
    write_file(&root.join("region").join("r.0.0.mca"), "region");

    let archive_path = dir.path().join("world.zip");
    {
        let file = fs::File::create(&archive_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = SimpleFileOptions::default();
        for entry in WalkDir::new(&root) {
            add_path_to_zip(&mut writer, &root, entry.unwrap().path(), options).unwrap();
        }
        writer.finish().unwrap();
    }

    let mut archive = zip::ZipArchive::new(fs::File::open(&archive_path).unwrap()).unwrap();
    let mut names: Vec<String> = (0..archive.len())
        .map(|index| archive.by_index(index).unwrap().name().to_string())
        .collect();
    names.sort();
    // The root itself is skipped; separators are always forward slashes.
    assert_eq!(names, vec!["level.dat", "region/", "region/r.0.0.mca"]);
    let mut contents = String::new();
    archive
        .by_name("region/r.0.0.mca")
        .unwrap()
        .read_to_string(&mut contents)
        .unwrap();
    assert_eq!(contents, "region");

    let out = dir.path().join("out");
    extract_zip_to_directory(&archive_path, &out).unwrap();
    assert_eq!(read(&out.join("level.dat")), "nbt");
}

#[test]
fn add_path_to_zip_rejects_paths_outside_root() {
    let dir = tempfile::tempdir().unwrap();
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let err = add_path_to_zip(
        &mut writer,
        &dir.path().join("root"),
        &dir.path().join("elsewhere"),
        SimpleFileOptions::default(),
    );
    assert!(err.is_err());
}
