//! Restoring a backup.

use super::*;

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
