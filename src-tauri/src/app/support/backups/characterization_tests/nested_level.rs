//! A `level-name` with subfolders (`maps/survival`) keeps the level below the
//! folders a backup takes worlds from.

use super::world_container::{
    back_up, level, refusal, restore, server, set_scope_in, shared_server,
};
use super::*;
use crate::app::support::testkit::write_server;

const LEVELS: [&str; 3] = [
    "maps/survival",
    "maps/survival_nether",
    "maps/survival_the_end",
];

fn set_level(server: &Path, level_name: &str) {
    write_file(
        &server.join("server.properties"),
        &format!("level-name={level_name}\n"),
    );
}

/// Writes the level and its dimension folders below `base`.
fn make_levels(base: &Path, marker: &str) {
    for name in LEVELS {
        make_world(base, name, marker);
    }
}

fn assert_levels(base: &Path, marker: &str) {
    for name in LEVELS {
        assert_eq!(level(&base.join(name)), marker, "{name}");
    }
}

fn recorded_levels(backup: &Path) -> Vec<String> {
    read_backup_metadata(backup).unwrap().level_worlds
}

/// Backs up, changes the levels and their neighbours, restores, and undoes the
/// restore with its safety snapshot.
fn round_trip(root: &Path, base: &Path, recorded_prefix: &str) {
    make_levels(base, "then");
    // Beside the level, and none of the server's business: a file, and a copy.
    write_file(&base.join("maps").join("notes.txt"), "keep");
    make_world(&base.join("maps"), "arena_old", "then");

    let backup = back_up(root);
    assert_eq!(
        recorded_levels(&backup),
        LEVELS.map(|name| format!("{recorded_prefix}{name}"))
    );
    assert!(
        list_backups(root)[0]
            .contents
            .contains(&"worlds".to_string())
    );
    assert!(!backup.join(recorded_prefix).join("maps/arena_old").exists());

    make_levels(base, "now");
    write_file(&base.join("maps/survival/newer.txt"), "x");
    make_world(&base.join("maps"), "arena_old", "now");
    assert!(skipped_restore_worlds(root, &backup).unwrap().is_none());

    let snapshot = restore(root, &backup);

    assert_levels(base, "then");
    assert!(!base.join("maps/survival/newer.txt").exists());
    assert_eq!(level(&base.join("maps/arena_old")), "now");
    assert_eq!(read(&base.join("maps/notes.txt")), "keep");
    assert!(!base.join("survival").exists());

    restore(root, &snapshot);
    assert_levels(base, "now");
    assert_eq!(read(&base.join("maps/survival/newer.txt")), "x");
    assert_eq!(level(&base.join("maps/arena_old")), "now");
}

#[test]
fn a_level_in_a_subfolder_is_backed_up_and_restored_in_place() {
    let dir = server("");
    let root = dir.path();
    set_level(root, "maps/survival");
    round_trip(root, root, "");
}

#[test]
fn a_level_in_a_subfolder_of_the_world_container_is_restored_there() {
    let dir = server("worlds");
    let root = dir.path();
    set_level(root, "maps/survival");
    round_trip(root, &root.join("worlds"), "mserve-world-container/");
    assert!(!root.join("maps").exists());
}

#[test]
fn a_launch_flag_names_the_level_in_a_subfolder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_server(root, "paper", "1.21.4", &["--world", "maps/survival"]);
    set_level(root, "world");
    round_trip(root, root, "");
}

#[test]
fn a_level_that_is_gone_is_put_back_at_its_path() {
    let dir = server("");
    let root = dir.path();
    set_level(root, "maps/survival");
    make_levels(root, "then");
    let backup = back_up(root);
    fs::remove_dir_all(root.join("maps")).unwrap();
    // The setting changed since: the backup still knows where the level was.
    set_level(root, "world");

    restore_backup_contents(root, &backup).unwrap();

    assert_levels(root, "then");
}

#[test]
fn a_single_name_level_keeps_the_old_layout() {
    let dir = server("");
    let root = dir.path();
    make_world(root, "world", "then");

    let backup = back_up(root);

    assert!(backup.join("world").join("level.dat").is_file());
    assert!(recorded_levels(&backup).is_empty());
}

#[test]
fn only_the_servers_own_nested_level_is_restored_into_a_shared_container() {
    let (_parent, root, shared) = shared_server(&[]);
    set_level(&root, "maps/survival");
    set_scope_in(&root, &["worlds"]);
    make_levels(&shared, "then");
    // Other servers' worlds, one with the same folder name.
    make_world(&shared, "survival", "theirs then");
    make_world(&shared.join("maps"), "lobby", "theirs then");

    let backup = back_up(&root);
    assert!(
        !backup
            .join("mserve-world-container")
            .join("maps/lobby")
            .exists()
    );
    make_levels(&shared, "now");
    make_world(&shared, "survival", "theirs now");
    make_world(&shared.join("maps"), "lobby", "theirs now");

    let skipped = skipped_restore_worlds(&root, &backup).unwrap().unwrap();
    assert_eq!(skipped.names, ["survival"]);
    let snapshot = restore(&root, &backup);

    assert_levels(&shared, "then");
    assert_eq!(level(&shared.join("survival")), "theirs now");
    assert_eq!(level(&shared.join("maps/lobby")), "theirs now");
    restore(&root, &snapshot);
    assert_levels(&shared, "now");

    // The server moved on to another level: the old one isn't its own now.
    set_level(&root, "maps/other");
    assert!(refusal(&root, &backup).contains("Nothing was restored."));
}

#[test]
fn a_level_mserve_cannot_copy_fails_the_backup_instead_of_leaving_it_out() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("server");
    fs::create_dir_all(&root).unwrap();
    write_server(&root, "paper", "1.21.4", &[]);
    let absolute = parent.path().join("elsewhere");
    let unsafe_names = [
        "..".to_string(),
        "../outside".to_string(),
        ".".to_string(),
        "maps/../../outside".to_string(),
        "plugins/level".to_string(),
        absolute.to_string_lossy().replace('\\', "/"),
    ];
    for name in unsafe_names {
        set_level(&root, &name);
        let folder = root.join(&name);
        write_file(&folder.join("level.dat"), "live");

        let error = snapshot_then_retain(&root, None, "manual", &[]).unwrap_err();

        assert!(error.contains("main world"), "{name}: {error}");
        assert!(list_backups(&root).is_empty(), "{name}");
        fs::remove_file(folder.join("level.dat")).unwrap();
    }
}

#[test]
fn an_unsafe_level_name_never_copies_or_replaces_more_than_worlds() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("server");
    fs::create_dir_all(&root).unwrap();
    write_server(&root, "paper", "1.21.4", &[]);
    make_world(&root, "world", "then");
    write_file(&parent.path().join("outside.txt"), "keep");
    for name in ["..", "../server", ".", "maps/.."] {
        set_level(&root, name);
        let backup = back_up(&root);
        assert!(recorded_levels(&backup).is_empty(), "{name}");
        assert!(!backup.join("server").exists(), "{name}");
        restore(&root, &backup);
        assert_eq!(level(&root.join("world")), "then", "{name}");
        assert_eq!(read(&parent.path().join("outside.txt")), "keep", "{name}");
    }
}

#[test]
fn an_edited_backup_record_cannot_send_a_restore_elsewhere() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("server");
    fs::create_dir_all(&root).unwrap();
    write_server(&root, "paper", "1.21.4", &[]);
    set_level(&root, "maps/survival");
    make_levels(&root, "then");
    let backup = back_up(&root);
    make_world(&backup.join("inactive"), "data", "planted");
    // Where the `..` entries below point from inside the backup.
    make_world(&root.join(".backups"), "outside", "planted");
    let mut metadata = read_backup_metadata(&backup).unwrap();
    for entry in [
        "../outside",
        "inactive/data",
        "maps/../../outside",
        "/abs/x",
    ] {
        metadata.level_worlds.push(entry.to_string());
    }
    write_backup_metadata(&backup, &metadata).unwrap();

    restore(&root, &backup);

    assert!(!root.join("inactive/data").exists());
    assert!(!parent.path().join("outside").exists());
    assert_levels(&root, "then");
}
