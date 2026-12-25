use super::*;
use std::fs;

fn world(base: &Path, path: &str) {
    let folder = base.join(path);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("level.dat"), "nbt").unwrap();
}

fn server() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("server.properties"), "level-name=world\n").unwrap();
    world(dir.path(), "world");
    dir
}

/// The relative paths with `/`, whatever the OS.
fn named(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .collect()
}

#[test]
fn worlds_up_to_two_folders_deep_are_the_servers_own() {
    let dir = server();
    world(dir.path(), "maps/arena");
    world(dir.path(), "maps/arena_nether");
    world(dir.path(), "worlds/minigames/bedwars");
    world(dir.path(), "a/b/c/too_deep");
    // A world's own folders are part of it.
    world(dir.path(), "maps/arena/dimensions/inner");

    let found = subfolder_worlds(dir.path());

    assert_eq!(
        named(&found.live),
        [
            "maps/arena",
            "maps/arena_nether",
            "worlds/minigames/bedwars"
        ]
    );
    assert!(found.unprotected.is_empty());
    assert!(found.copies.is_empty());
    assert!(!found.gave_up);
    assert_eq!(found.base, dir.path());
}

#[test]
fn folders_that_look_like_archives_are_named_and_not_backed_up() {
    let dir = server();
    world(dir.path(), "backups/2026-01-01/world");
    world(dir.path(), "backups/2026-01-02/world");
    world(dir.path(), "WorldBackups/lobby");
    world(dir.path(), "old/lobby_one");
    world(dir.path(), "maps/2026-01-31_12-00/lobby_two");
    world(dir.path(), "maps/lobby_three - Copy");
    world(dir.path(), "maps/hub_bak");
    // A copy of a whole server.
    world(dir.path(), "test-server/lobby_four");
    fs::write(dir.path().join("test-server/server.properties"), "").unwrap();
    // An archive folder without worlds (zips) isn't worth mentioning.
    fs::create_dir_all(dir.path().join("archive/zips")).unwrap();

    let found = subfolder_worlds(dir.path());

    assert!(found.live.is_empty(), "{:?}", found.live);
    assert!(found.unprotected.is_empty(), "{:?}", found.unprotected);
    assert_eq!(
        named(&found.copies),
        [
            "WorldBackups",
            "backups",
            "maps/2026-01-31_12-00",
            "maps/hub_bak",
            "maps/lobby_three - Copy",
            "old",
            "test-server"
        ]
    );
}

#[test]
fn names_that_only_resemble_an_archive_stay_live() {
    let dir = server();
    for path in [
        "maps/golden_temple",
        "maps/oldtown",
        "maps/bakery",
        "maps/arena_2",
        "maps/season-3",
        "events/summer2026",
    ] {
        world(dir.path(), path);
    }

    let found = subfolder_worlds(dir.path());

    assert_eq!(found.live.len(), 6, "{:?}", found.copies);
}

#[test]
fn a_world_with_another_worlds_name_is_listed_and_not_backed_up() {
    let dir = server();
    world(dir.path(), "saves/monday/world");
    world(dir.path(), "arenas/bedwars/map1");
    world(dir.path(), "arenas/skywars/map1");
    world(dir.path(), "lobby");
    world(dir.path(), "spare/Lobby");
    world(dir.path(), "arenas/duel");

    let found = subfolder_worlds(dir.path());

    assert_eq!(named(&found.live), ["arenas/duel"]);
    assert_eq!(
        named(&found.unprotected),
        [
            "arenas/bedwars/map1",
            "arenas/skywars/map1",
            "saves/monday/world",
            "spare/Lobby"
        ]
    );
}

#[test]
fn folders_mserve_and_the_server_fill_are_never_looked_into() {
    let dir = server();
    for path in [
        "plugins/Multiverse/template",
        "mods/some/world_a",
        "config/some/world_b",
        "inactive/worlds/world_c",
        ".backups/2026/world_d",
        "libraries/x/world_e",
        "logs/x/world_f",
        "cache/x/world_g",
        "maps/.trash/world_h",
    ] {
        world(dir.path(), path);
    }

    let found = subfolder_worlds(dir.path());

    assert!(found.live.is_empty(), "{:?}", found.live);
    assert!(found.unprotected.is_empty());
    assert!(found.copies.is_empty(), "{:?}", found.copies);
}

#[test]
fn links_are_not_followed() {
    let dir = server();
    let elsewhere = tempfile::tempdir().unwrap();
    world(elsewhere.path(), "linked_world");
    fs::create_dir_all(dir.path().join("maps")).unwrap();
    let link = dir.path().join("maps").join("link");
    #[cfg(unix)]
    std::os::unix::fs::symlink(elsewhere.path(), &link).unwrap();
    // A junction needs no special rights, unlike a symlink on Windows.
    #[cfg(windows)]
    assert!(
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(elsewhere.path())
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(link.join("linked_world").join("level.dat").is_file());

    let found = subfolder_worlds(dir.path());

    assert!(found.live.is_empty(), "{:?}", found.live);
}

#[test]
fn the_levels_own_folders_are_left_to_the_level() {
    let dir = server();
    fs::write(
        dir.path().join("server.properties"),
        "level-name=backups/survival\n",
    )
    .unwrap();
    world(dir.path(), "backups/survival");
    world(dir.path(), "backups/survival_nether");
    world(dir.path(), "maps/survival");

    let found = subfolder_worlds(dir.path());

    assert!(found.live.is_empty(), "{:?}", found.live);
    assert!(found.copies.is_empty(), "{:?}", found.copies);
    // It carries the level's name, so it may be a copy of it.
    assert_eq!(named(&found.unprotected), ["maps/survival"]);
}

#[test]
fn worlds_in_a_container_outside_the_server_folder_are_not_backed_up() {
    let root = tempfile::tempdir().unwrap();
    let server = root.path().join("server");
    let container = root.path().join("shared");
    fs::create_dir_all(&server).unwrap();
    fs::write(
        server.join("mserve.json"),
        serde_json::json!({ "custom_flags": ["--universe", "../shared"] }).to_string(),
    )
    .unwrap();
    world(&container, "maps/arena");
    // Another server keeping its folder there.
    world(&container, "neighbour/maps/theirs");
    fs::write(container.join("neighbour/server.properties"), "").unwrap();

    let found = subfolder_worlds(&server);

    assert!(found.live.is_empty());
    assert_eq!(named(&found.unprotected), ["maps/arena"]);
    assert!(found.copies.is_empty(), "{:?}", found.copies);
}

#[test]
fn worlds_below_finds_every_world_however_it_is_named() {
    let dir = tempfile::tempdir().unwrap();
    world(dir.path(), "arena");
    world(dir.path(), "backups/old");

    assert_eq!(named(&worlds_below(dir.path())), ["arena", "backups/old"]);
}
