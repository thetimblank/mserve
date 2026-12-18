//! Metadata, what a backup covers, and taking snapshots.

use super::*;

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
    crate::app::support::testkit::write_server(
        dir.path(),
        "paper",
        "1.21.4",
        &["--universe", "worlds"],
    );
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
