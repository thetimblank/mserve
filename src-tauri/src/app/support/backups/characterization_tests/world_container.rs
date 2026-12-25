//! BUG-093: servers that keep their worlds in a world container.

use super::*;
use crate::app::support::testkit::write_server;

/// A Paper server whose bukkit.yml sets `container` as the world container
/// (none when empty), with worlds and configs in its backup scope.
fn server(container: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write_mserve_json(dir.path(), provider_json("paper"));
    set_container(dir.path(), container);
    dir
}

fn set_container(server: &Path, container: &str) {
    write_file(
        &server.join("bukkit.yml"),
        &format!("settings:\n  world-container: '{container}'\n"),
    );
}

fn set_scope(server: &Path, scope: &[&str]) {
    let mut config = provider_json("paper");
    config["backup_scope"] = serde_json::json!(scope);
    write_mserve_json(server, config);
}

fn level(world: &Path) -> String {
    read(&world.join("level.dat"))
}

fn back_up(server: &Path) -> PathBuf {
    PathBuf::from(
        create_backup_snapshot(server, None, "manual")
            .unwrap()
            .directory,
    )
}

/// What `restore_server_backup` does: the safety snapshot, then the restore.
fn restore(server: &Path, backup: &Path) -> PathBuf {
    let (snapshot, _) = snapshot_before_restore(server, backup).unwrap();
    restore_backup_contents(server, backup).unwrap();
    PathBuf::from(snapshot.expect("a safety snapshot").directory)
}

/// A restore that must be refused without changing or adding anything.
fn refusal(server: &Path, backup: &Path) -> String {
    let count = || list_backups(server).len();
    let before = count();
    let error = snapshot_before_restore(server, backup).unwrap_err();
    assert_eq!(restore_backup_contents(server, backup).unwrap_err(), error);
    assert_eq!(count(), before);
    error
}

#[test]
fn a_backup_holds_the_container_worlds_and_a_restore_puts_them_back() {
    let dir = server("worlds");
    let root = dir.path();
    let container = root.join("worlds");
    make_world(&container, "world", "then");
    make_world(&container, "world_nether", "then");
    // Left in the server folder, where the server no longer looks.
    make_world(root, "world", "unused");

    let backup = back_up(root);
    make_world(&container, "world", "now");
    fs::remove_dir_all(container.join("world_nether")).unwrap();

    let snapshot = restore(root, &backup);

    assert_eq!(level(&container.join("world")), "then");
    assert_eq!(level(&container.join("world_nether")), "then");
    assert_eq!(level(&root.join("world")), "unused");

    // Restoring the safety snapshot undoes the restore.
    restore(root, &snapshot);
    assert_eq!(level(&container.join("world")), "now");
    assert_eq!(level(&root.join("world")), "unused");
}

#[test]
fn a_universe_flag_outside_the_server_folder_is_backed_up_and_restored() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("server");
    let outside = parent.path().join("universe");
    fs::create_dir_all(&root).unwrap();
    write_server(&root, "vanilla", "1.21.4", &["--universe", "../universe"]);
    make_world(&outside, "world", "then");
    write_file(&outside.join("notes.txt"), "not a world");

    let backup = back_up(&root);
    assert_eq!(list_backups(&root)[0].contents, vec!["worlds"]);
    make_world(&outside, "world", "now");
    write_file(&outside.join("world").join("newer.txt"), "x");

    let snapshot = restore(&root, &backup);

    assert_eq!(level(&outside.join("world")), "then");
    assert!(!outside.join("world").join("newer.txt").exists());
    assert_eq!(read(&outside.join("notes.txt")), "not a world");
    assert!(!root.join("world").exists());
    restore(&root, &snapshot);
    assert_eq!(level(&outside.join("world")), "now");
}

#[test]
fn a_missing_container_outside_the_server_folder_fails_instead_of_skipping_the_worlds() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("server");
    let outside = parent.path().join("drive");
    fs::create_dir_all(&root).unwrap();
    write_server(&root, "vanilla", "1.21.4", &["--universe", "../drive"]);
    set_universe_scope(&root);
    make_world(&outside, "world", "then");
    write_file(&root.join("server.properties"), "motd=then");
    let backup = back_up(&root);
    fs::remove_dir_all(&outside).unwrap();
    // A leftover in the server folder must not be taken for the server's world.
    make_world(&root, "world", "unused");

    assert!(
        snapshot_then_retain(&root, None, "manual", &[])
            .unwrap_err()
            .contains("can't open this server's world folder")
    );
    assert!(refusal(&root, &backup).contains("can't open this server's world folder"));
    assert_eq!(level(&root.join("world")), "unused");
    assert!(!outside.exists());
}

fn set_universe_scope(server: &Path) {
    let text = read(&server.join("mserve.json"));
    let mut config: serde_json::Value = serde_json::from_str(&text).unwrap();
    config["backup_scope"] = serde_json::json!(["worlds", "configs"]);
    write_file(&server.join("mserve.json"), &config.to_string());
}

#[test]
fn a_container_the_server_has_not_created_yet_is_not_an_error() {
    let dir = server("worlds");
    let root = dir.path();
    set_scope(root, &["worlds", "configs"]);
    let backup = back_up(root);
    assert_eq!(list_backups(root)[0].contents, vec!["configs"]);
    assert!(backup.join("bukkit.yml").is_file());

    // And a restore creates it.
    make_world(&root.join("worlds"), "world", "then");
    let with_worlds = back_up(root);
    fs::remove_dir_all(root.join("worlds")).unwrap();
    restore(root, &with_worlds);
    assert_eq!(level(&root.join("worlds").join("world")), "then");
}

#[test]
fn a_backup_from_before_containers_were_copied_restores_into_the_server_folder() {
    let dir = server("worlds");
    let root = dir.path();
    make_world(&root.join("worlds"), "world", "live");
    make_world(root, "world", "unused now");
    // The old layout: root worlds only, and nothing recorded about containers.
    let old = root.join(".backups").join("old");
    make_world(&old, "world", "unused then");
    write_file(&old.join("bukkit.yml"), &read(&root.join("bukkit.yml")));

    restore(root, &old);

    assert_eq!(level(&root.join("world")), "unused then");
    assert_eq!(level(&root.join("worlds").join("world")), "live");
}

#[test]
fn worlds_follow_a_container_set_after_the_backup() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("server");
    fs::create_dir_all(&root).unwrap();
    write_server(&root, "paper", "1.21.4", &[]);
    make_world(&root, "world", "then");
    let backup = back_up(&root);

    // The user moved the worlds and pointed the launch flags at them.
    write_server(&root, "paper", "1.21.4", &["--universe", "worlds"]);
    make_world(&root.join("worlds"), "world", "now");
    fs::remove_dir_all(root.join("world")).unwrap();

    restore(&root, &backup);

    assert_eq!(level(&root.join("worlds").join("world")), "then");
    assert!(!root.join("world").exists());
}

#[test]
fn worlds_follow_a_container_removed_after_the_backup() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("server");
    fs::create_dir_all(&root).unwrap();
    write_server(&root, "paper", "1.21.4", &["--universe", "worlds"]);
    make_world(&root.join("worlds"), "world", "then");
    make_world(&root, "world", "unused");
    let backup = back_up(&root);

    write_server(&root, "paper", "1.21.4", &[]);
    fs::remove_dir_all(root.join("worlds")).unwrap();

    restore(&root, &backup);

    // The world in use wins over the leftover of the same name.
    assert_eq!(level(&root.join("world")), "then");
    assert!(!root.join("worlds").exists());
}

#[test]
fn restored_settings_decide_which_folder_gets_the_worlds() {
    let dir = server("worlds");
    let root = dir.path();
    set_scope(root, &["worlds", "configs"]);
    make_world(&root.join("worlds"), "world", "then");
    let backup = back_up(root);

    // Since then the container was removed; restoring the configs brings it back.
    set_container(root, "");
    make_world(root, "world", "now");
    make_world(&root.join("worlds"), "world", "stale");

    let snapshot = restore(root, &backup);

    assert_eq!(level(&root.join("worlds").join("world")), "then");
    assert_eq!(level(&root.join("world")), "now");
    // Undoing brings back the old settings and leaves the current world alone,
    // and the replaced container world is still kept in the snapshot.
    assert_eq!(
        level(&snapshot.join("mserve-world-container").join("world")),
        "stale"
    );
    restore(root, &snapshot);
    assert_eq!(level(&root.join("world")), "now");
}

#[test]
fn a_restore_that_would_move_between_two_containers_is_refused() {
    let dir = server("first");
    let root = dir.path();
    set_scope(root, &["worlds", "configs"]);
    make_world(&root.join("first"), "world", "old first");
    let backup = back_up(root);

    set_container(root, "second");
    make_world(&root.join("second"), "world", "second");

    let error = refusal(root, &backup);
    assert!(error.contains("Change the world container setting back"));
    assert_eq!(level(&root.join("second").join("world")), "second");
    assert_eq!(level(&root.join("first").join("world")), "old first");
}

#[test]
fn a_container_above_the_server_folder_never_copies_or_replaces_the_server() {
    let parent = tempfile::tempdir().unwrap();
    // The server folder is itself named like a world.
    let root = parent.path().join("world");
    fs::create_dir_all(&root).unwrap();
    write_server(&root, "vanilla", "1.21.4", &["--universe", ".."]);
    make_world(parent.path(), "survival", "s");

    let backup = back_up(&root);
    let contained = backup.join("mserve-world-container");
    assert!(contained.join("survival").is_dir());
    assert!(!contained.join("world").exists());

    make_world(&contained, "world", "from elsewhere");
    assert!(refusal(&root, &backup).contains("replace the server folder"));
    assert!(root.join("mserve.json").is_file());
}
