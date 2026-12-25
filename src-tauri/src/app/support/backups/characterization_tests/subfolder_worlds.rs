//! Worlds a multi-world plugin keeps in subfolders (`maps/arena`).

use super::world_container::{back_up, level, refusal, restore, server};
use super::*;

fn recorded(backup: &Path) -> Vec<String> {
    read_backup_metadata(backup).unwrap().level_worlds
}

/// Writes the main world, two plugin worlds below `base` and a plugin's copy.
fn make_worlds(base: &Path, marker: &str) {
    make_world(base, "world", marker);
    make_world(&base.join("maps"), "arena", marker);
    make_world(&base.join("minigames/maps"), "bedwars", marker);
    make_world(&base.join("backups/2026-01-01"), "world", marker);
}

/// Backs up, changes the worlds, restores, then undoes the restore with its
/// safety snapshot.
fn round_trip(root: &Path, base: &Path, prefix: &str) {
    make_worlds(base, "then");
    let backup = back_up(root);
    assert_eq!(
        recorded(&backup),
        ["maps/arena", "minigames/maps/bedwars"].map(|name| format!("{prefix}{name}"))
    );
    assert!(!backup.join(prefix).join("backups").exists());

    make_worlds(base, "now");
    write_file(&base.join("maps/arena/newer.txt"), "x");
    // Made since the backup: not the backup's to delete.
    make_world(&base.join("maps"), "lobby", "now");

    let snapshot = restore(root, &backup);

    for name in ["world", "maps/arena", "minigames/maps/bedwars"] {
        assert_eq!(level(&base.join(name)), "then", "{name}");
    }
    assert!(!base.join("maps/arena/newer.txt").exists());
    assert_eq!(level(&base.join("maps/lobby")), "now");
    assert_eq!(level(&base.join("backups/2026-01-01/world")), "now");
    assert!(!base.join("arena").exists());

    restore(root, &snapshot);
    for name in [
        "world",
        "maps/arena",
        "minigames/maps/bedwars",
        "maps/lobby",
    ] {
        assert_eq!(level(&base.join(name)), "now", "{name}");
    }
    assert_eq!(read(&base.join("maps/arena/newer.txt")), "x");
}

#[test]
fn subfolder_worlds_are_backed_up_and_restored_in_place() {
    let dir = server("");
    round_trip(dir.path(), dir.path(), "");
}

#[test]
fn subfolder_worlds_of_a_world_container_are_restored_there() {
    let dir = server("worlds");
    let root = dir.path();
    round_trip(root, &root.join("worlds"), "mserve-world-container/");
    assert!(!root.join("maps").exists());
}

#[test]
fn a_backup_from_before_subfolder_worlds_leaves_them_alone() {
    let dir = server("");
    let root = dir.path();
    make_world(root, "world", "now");
    make_world(&root.join("maps"), "arena", "now");
    let old = root.join(".backups").join("2026-01-01_00.00.00");
    make_world(&old, "world", "then");

    restore(root, &old);

    assert_eq!(level(&root.join("world")), "then");
    assert_eq!(level(&root.join("maps/arena")), "now");
}

#[test]
fn a_restore_never_deletes_worlds_the_backup_does_not_bring_back() {
    let dir = server("");
    let root = dir.path();
    // `maps` was a world when the backup was taken. Since then it has become a
    // folder of worlds.
    make_world(root, "maps", "then");
    let backup = back_up(root);
    fs::remove_dir_all(root.join("maps")).unwrap();
    make_world(&root.join("maps"), "arena", "now");

    let error = refusal(root, &backup);

    assert!(error.contains("arena"), "{error}");
    assert_eq!(level(&root.join("maps/arena")), "now");
}
