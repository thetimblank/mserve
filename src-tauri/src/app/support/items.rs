use super::super::{ItemActionPayload, ToggleItemPayload};
use super::scan::{ListedNestedWorld, listed_nested_worlds};
use super::world_folders::{
    ensure_container_reachable, launch_level_name, level_directory, server_world_container,
    subfolder_worlds, worlds_directory,
};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// True for a bare file/folder name: exactly one normal path component, so it
/// can't escape (or *be*) its slot root. Rejects `.`, `..` and separators; on
/// Windows a drive-relative `C:x` parses as a prefix component and fails too.
pub(in crate::app) fn is_simple_relative_name(name: &str) -> bool {
    if name.is_empty() || name.contains(['/', '\\']) || name.contains("..") {
        return false;
    }
    let mut components = Path::new(name).components();
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    )
}

/// The world listed as `file` when it lies in a subfolder (`maps/survival`).
/// Only the worlds the scan lists match, so a name from the frontend can't reach
/// anything else.
fn nested_world(directory: &Path, item_type: &str, file: &str) -> Option<ListedNestedWorld> {
    if item_type != "world" || !file.contains('/') {
        return None;
    }
    listed_nested_worlds(directory, &subfolder_worlds(directory))
        .into_iter()
        .find(|world| world.name == file)
}

/// The folder of `nested_world`.
pub(in crate::app) fn nested_world_folder(
    directory: &Path,
    item_type: &str,
    file: &str,
) -> Option<PathBuf> {
    nested_world(directory, item_type, file).map(|world| world.path)
}

pub(in crate::app) fn item_roots(
    directory: &Path,
    item_type: &str,
) -> Result<(PathBuf, PathBuf), String> {
    let inactive_root = directory.join("inactive");
    match item_type {
        "plugin" => Ok((directory.join("plugins"), inactive_root.join("plugins"))),
        "mod" => Ok((directory.join("mods"), inactive_root.join("mods"))),
        "world" => Ok((worlds_directory(directory), inactive_root.join("worlds"))),
        "datapack" => Ok((
            level_directory(directory).join("datapacks"),
            inactive_root.join("datapacks"),
        )),
        _ => Err("Unsupported item type.".to_string()),
    }
}

/// Fails when worlds and datapacks belong in a folder that isn't there, such as
/// one on an unplugged drive, before something creates it in the wrong place.
pub(in crate::app) fn ensure_item_root_reachable(
    directory: &Path,
    item_type: &str,
) -> Result<(), String> {
    if !matches!(item_type, "world" | "datapack") {
        return Ok(());
    }
    match server_world_container(directory, |file| directory.join(file)) {
        Some(container) => ensure_container_reachable(directory, &container),
        None => Ok(()),
    }
}

pub(in crate::app) fn resolve_item_locations(
    directory: &Path,
    item_type: &str,
    file: &str,
) -> Result<(PathBuf, PathBuf), String> {
    let (active_parent, inactive_parent) = item_roots(directory, item_type)?;
    Ok((active_parent.join(file), inactive_parent.join(file)))
}

pub(in crate::app) fn remove_item_to_trash(payload: &ItemActionPayload) -> Result<(), String> {
    let directory = PathBuf::from(payload.directory.trim());
    if !directory.exists() || !directory.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }

    let file = payload.file.trim();
    let target = match nested_world_folder(&directory, &payload.item_type, file) {
        Some(nested) => nested,
        None => {
            if !is_simple_relative_name(file) {
                return Err("Invalid item path.".to_string());
            }
            let (active_path, inactive_path) =
                resolve_item_locations(&directory, payload.item_type.as_str(), file)?;
            if active_path.exists() {
                active_path
            } else if inactive_path.exists() {
                inactive_path
            } else {
                return Err("Item not found.".to_string());
            }
        }
    };

    trash::delete(&target).map_err(|err| err.to_string())?;
    super::content_meta::forget_content_meta(&directory, payload.item_type.as_str(), file);
    Ok(())
}

pub(in crate::app) fn toggle_item_activation(payload: ToggleItemPayload) -> Result<(), String> {
    let directory = PathBuf::from(payload.directory.trim());
    if !directory.exists() || !directory.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }

    let file = payload.file.trim();
    if let Some(world) = nested_world(&directory, &payload.item_type, file) {
        // Moved aside, it would lose where it belongs.
        return Err(
            if world.is_level && launch_level_name(&directory).is_some() {
                format!(
                    "\"{file}\" is in a subfolder and set by a launch option, so mserve can't deactivate it. To load another world, change the launch option that names it (such as --world)."
                )
            } else if world.is_level {
                format!(
                    "\"{file}\" is in a subfolder (level-name), so mserve can't deactivate it. To load another world, change level-name in server.properties."
                )
            } else {
                format!("\"{file}\" is in a subfolder, so mserve can't deactivate it.")
            },
        );
    }
    if !is_simple_relative_name(file) {
        return Err("Invalid item path.".to_string());
    }

    let (active_parent, inactive_parent) = item_roots(&directory, payload.item_type.as_str())?;

    let from_path = if payload.activate {
        inactive_parent.join(file)
    } else {
        active_parent.join(file)
    };

    let to_path = if payload.activate {
        active_parent.join(file)
    } else {
        inactive_parent.join(file)
    };

    if !from_path.exists() {
        return Err("Item not found in expected source location.".to_string());
    }
    // `rename` silently replaces a same-named file, which would destroy the
    // other copy (the scan only shows one of them).
    if to_path.exists() {
        return Err(format!(
            "An item named \"{file}\" already exists in the {} folder. Remove one copy first.",
            if payload.activate {
                "active"
            } else {
                "disabled"
            }
        ));
    }

    ensure_item_root_reachable(&directory, &payload.item_type)?;
    if let Some(parent) = to_path.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }

    fs::rename(&from_path, &to_path).map_err(|err| {
        if err.kind() == io::ErrorKind::CrossesDevices {
            format!(
                "mserve can't move \"{file}\" because it would go to another drive. Move it by hand from {} to {}.",
                from_path.display(),
                to_path.display()
            )
        } else {
            err.to_string()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::super::testkit::write_server;
    use super::*;

    #[test]
    fn simple_names_are_single_normal_components() {
        assert!(is_simple_relative_name("world"));
        assert!(is_simple_relative_name("WorldEdit-7.3.jar"));
        assert!(is_simple_relative_name(".hidden"));
        assert!(!is_simple_relative_name(""));
        assert!(!is_simple_relative_name("."));
        assert!(!is_simple_relative_name(".."));
        assert!(!is_simple_relative_name("a/b"));
        assert!(!is_simple_relative_name("a\\b"));
        // Drive-relative on Windows; an ordinary name elsewhere.
        assert_eq!(is_simple_relative_name("C:evil"), !cfg!(windows));
    }

    #[test]
    fn toggle_refuses_to_overwrite_a_same_named_item() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("plugins")).unwrap();
        fs::create_dir_all(dir.path().join("inactive").join("plugins")).unwrap();
        fs::write(dir.path().join("plugins").join("Foo.jar"), b"new").unwrap();
        fs::write(
            dir.path().join("inactive").join("plugins").join("Foo.jar"),
            b"old",
        )
        .unwrap();

        let result = toggle_item_activation(ToggleItemPayload {
            directory: dir.path().to_string_lossy().to_string(),
            item_type: "plugin".to_string(),
            file: "Foo.jar".to_string(),
            activate: false,
        });
        assert!(result.is_err());
        assert_eq!(
            fs::read(dir.path().join("inactive").join("plugins").join("Foo.jar")).unwrap(),
            b"old"
        );
    }

    fn write_level_name(dir: &Path, value: &str) {
        fs::write(
            dir.join("server.properties"),
            format!("motd=x\nlevel-name={value}\n"),
        )
        .unwrap();
    }

    #[test]
    fn a_world_in_a_subfolder_is_found_by_its_path_and_not_deactivated() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_level_name(root, "maps/survival");
        let level = root.join("maps").join("survival");
        fs::create_dir_all(&level).unwrap();
        fs::write(level.join("level.dat"), b"x").unwrap();
        fs::write(root.join("maps").join("notes.txt"), b"keep").unwrap();
        let directory = root.to_string_lossy().to_string();
        let action = |file: &str| ItemActionPayload {
            directory: directory.clone(),
            item_type: "world".to_string(),
            file: file.to_string(),
        };

        let error = toggle_item_activation(ToggleItemPayload {
            directory: directory.clone(),
            item_type: "world".to_string(),
            file: "maps/survival".to_string(),
            activate: false,
        })
        .unwrap_err();
        assert!(error.contains("level-name"), "{error}");
        assert!(level.is_dir());

        // Only the listed path is accepted, not any path with a separator.
        for file in ["maps", "maps/survival/..", "maps/notes.txt"] {
            assert!(nested_world_folder(root, "world", file).is_none(), "{file}");
        }
        // What delete sends to the trash is that folder and nothing else.
        assert_eq!(
            nested_world_folder(root, "world", "maps/survival"),
            Some(level.clone())
        );
        assert!(nested_world_folder(root, "datapack", "maps/survival").is_none());
        assert!(remove_item_to_trash(&action("maps/../maps/survival")).is_err());
    }

    #[test]
    fn datapack_roots_follow_level_name() {
        let dir = tempfile::tempdir().unwrap();
        let datapacks = |dir: &Path| item_roots(dir, "datapack").unwrap().0;

        // No server.properties yet: the server's default world folder.
        assert_eq!(
            datapacks(dir.path()),
            dir.path().join("world").join("datapacks")
        );

        write_level_name(dir.path(), "survival");
        assert_eq!(
            datapacks(dir.path()),
            dir.path().join("survival").join("datapacks")
        );

        // Java `.properties` escapes are decoded like the server does.
        write_level_name(dir.path(), r"Caf\u00e9");
        assert_eq!(
            datapacks(dir.path()),
            dir.path().join("Caf\u{e9}").join("datapacks")
        );

        // `.` and `..` that stay inside the server folder resolve like a path.
        write_level_name(dir.path(), "./worlds/../survival");
        assert_eq!(
            datapacks(dir.path()),
            dir.path().join("survival").join("datapacks")
        );
    }

    #[test]
    fn datapack_roots_follow_the_level_a_launch_flag_names() {
        let root = |provider: &str, flags: &[&str]| {
            let dir = tempfile::tempdir().unwrap();
            write_server(dir.path(), provider, "1.21.4", flags);
            write_level_name(dir.path(), "survival");
            let datapacks = item_roots(dir.path(), "datapack").unwrap().0;
            datapacks
                .strip_prefix(dir.path())
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        };

        assert_eq!(root("paper", &["--world", "lobby"]), "lobby/datapacks");
        assert_eq!(root("paper", &["-w", "maps/hub"]), "maps/hub/datapacks");
        assert_eq!(root("purpur", &["--level-name=hub"]), "hub/datapacks");
        assert_eq!(root("vanilla", &["--world", "lobby"]), "lobby/datapacks");
        // Vanilla knows no `-w`, and a flag can't lead out of the server folder.
        assert_eq!(root("vanilla", &["-w", "lobby"]), "survival/datapacks");
        assert_eq!(root("paper", &["--world", "../other"]), "world/datapacks");
        assert_eq!(
            root("paper", &["--universe", "worlds", "--world", "lobby"]),
            "worlds/lobby/datapacks"
        );
    }

    #[test]
    fn a_world_in_a_subfolder_is_kept_where_it_is() {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["maps/arena", "saves/arena_two", "lobby"] {
            fs::create_dir_all(dir.path().join(folder)).unwrap();
            fs::write(dir.path().join(folder).join("level.dat"), "nbt").unwrap();
        }
        let toggle = |file: &str| {
            toggle_item_activation(ToggleItemPayload {
                directory: dir.path().to_string_lossy().to_string(),
                item_type: "world".to_string(),
                file: file.to_string(),
                activate: false,
            })
        };

        let error = toggle("maps/arena").unwrap_err();
        assert!(error.contains("in a subfolder"), "{error}");
        assert!(!error.contains("level-name"), "{error}");
        assert_eq!(
            nested_world_folder(dir.path(), "world", "maps/arena"),
            Some(dir.path().join("maps").join("arena"))
        );
        // Only worlds the scan lists, never any path the frontend names.
        for file in ["maps/nothing", "maps/../lobby", "../elsewhere/world"] {
            assert_eq!(nested_world_folder(dir.path(), "world", file), None);
        }
    }

    #[test]
    fn a_level_set_by_a_launch_option_is_named_as_that() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("maps/hub")).unwrap();
        fs::write(dir.path().join("maps/hub/level.dat"), "nbt").unwrap();
        fs::write(
            dir.path().join("mserve.json"),
            serde_json::json!({ "custom_flags": ["--world", "maps/hub"] }).to_string(),
        )
        .unwrap();

        let error = toggle_item_activation(ToggleItemPayload {
            directory: dir.path().to_string_lossy().to_string(),
            item_type: "world".to_string(),
            file: "maps/hub".to_string(),
            activate: false,
        })
        .unwrap_err();

        assert!(error.contains("launch option"), "{error}");
        assert!(!error.contains("level-name"), "{error}");
    }

    #[test]
    fn a_level_name_outside_the_server_folder_falls_back_to_world() {
        let dir = tempfile::tempdir().unwrap();
        for value in ["../elsewhere", "survival/../../elsewhere", "/abs/world"] {
            write_level_name(dir.path(), value);
            assert_eq!(
                item_roots(dir.path(), "datapack").unwrap().0,
                dir.path().join("world").join("datapacks"),
                "level-name={value}"
            );
        }
    }

    #[test]
    fn toggling_a_datapack_moves_it_out_of_the_level_name_world() {
        let dir = tempfile::tempdir().unwrap();
        write_level_name(dir.path(), "survival");
        let active = dir.path().join("survival").join("datapacks");
        fs::create_dir_all(&active).unwrap();
        fs::write(active.join("pack.zip"), b"zip").unwrap();

        toggle_item_activation(ToggleItemPayload {
            directory: dir.path().to_string_lossy().to_string(),
            item_type: "datapack".to_string(),
            file: "pack.zip".to_string(),
            activate: false,
        })
        .unwrap();

        assert!(!active.join("pack.zip").exists());
        assert!(
            dir.path()
                .join("inactive")
                .join("datapacks")
                .join("pack.zip")
                .exists()
        );
        assert!(!dir.path().join("world").exists());
    }

    /// The active root of `item_type`, relative to the server folder.
    fn active_root(dir: &Path, item_type: &str) -> PathBuf {
        let root = item_roots(dir, item_type).unwrap().0;
        root.strip_prefix(dir).unwrap().to_path_buf()
    }

    #[test]
    fn worlds_and_datapacks_follow_world_container_in_bukkit_yml() {
        // BUG-047
        let dir = tempfile::tempdir().unwrap();
        write_server(dir.path(), "paper", "1.21.4", &[]);
        write_level_name(dir.path(), "survival");
        for (yaml, container) in [
            ("settings:\n  world-container: worlds\n", "worlds"),
            (
                "# notes\r\nsettings:\r\n  allow-end: true\r\n  # world-container: old\r\n  world-container: './data/worlds/' # SSD\r\nspawn-limits:\r\n  monsters: 70\r\n",
                "data/worlds",
            ),
            ("settings:\n  world-container: a/../b\n", "b"),
            ("settings:\n  world-container: .\n", ""),
            ("settings:\n  allow-end: true\n", ""),
            // Only the key right under `settings` counts.
            ("world-container: worlds\n", ""),
            ("settings:\n  other:\n    world-container: worlds\n", ""),
            (
                "settings:\n  allow-end: true\nother:\n  world-container: worlds\n",
                "",
            ),
        ] {
            fs::write(dir.path().join("bukkit.yml"), yaml).unwrap();
            assert_eq!(
                active_root(dir.path(), "world"),
                Path::new(container),
                "{yaml}"
            );
            assert_eq!(
                active_root(dir.path(), "datapack"),
                Path::new(container).join("survival").join("datapacks"),
                "{yaml}"
            );
        }
    }

    /// A Paper server beside the folder `shared` it keeps its worlds in.
    fn server_with_outside_container() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let parent = tempfile::tempdir().unwrap();
        let server = parent.path().join("server");
        let shared = parent.path().join("shared");
        fs::create_dir_all(&server).unwrap();
        write_server(&server, "paper", "1.21.4", &["--universe", "../shared"]);
        (parent, server, shared)
    }

    #[test]
    fn worlds_and_datapacks_follow_a_container_outside_the_server_folder() {
        // BUG-115
        let (parent, server, shared) = server_with_outside_container();
        let roots = |server: &Path| {
            (
                item_roots(server, "world").unwrap().0,
                item_roots(server, "datapack").unwrap().0,
            )
        };
        write_level_name(&server, "survival");
        let expected = (shared.clone(), shared.join("survival").join("datapacks"));
        assert_eq!(roots(&server), expected);

        // Bukkit's own setting, relative and absolute.
        write_server(&server, "paper", "1.21.4", &[]);
        for value in ["../shared".to_string(), shared.display().to_string()] {
            fs::write(
                server.join("bukkit.yml"),
                format!("settings:\n  world-container: {value}\n"),
            )
            .unwrap();
            assert_eq!(roots(&server), expected, "{value}");
        }

        // A level name can't lead out of the container.
        for value in ["../elsewhere", "."] {
            write_level_name(&server, value);
            assert_eq!(roots(&server).1, shared.join("world").join("datapacks"));
        }

        // An absolute path to a folder inside the server folder.
        let inside = server.join("worlds");
        let flag = inside.display().to_string();
        write_server(&server, "paper", "1.21.4", &["--universe", &flag]);
        assert_eq!(roots(&server).0, inside);
        drop(parent);
    }

    #[test]
    fn a_world_outside_the_server_folder_is_listed_and_can_be_moved_aside() {
        // BUG-115
        let (_parent, server, shared) = server_with_outside_container();
        for folder in ["survival", "maps/arena"] {
            fs::create_dir_all(shared.join(folder)).unwrap();
            fs::write(shared.join(folder).join("level.dat"), "nbt").unwrap();
        }
        let listed = || {
            super::super::list_worlds(&server)
                .into_iter()
                .map(|world| (world.file, world.activated, world.not_backed_up))
                .collect::<Vec<_>>()
        };
        let arena = ("maps/arena".to_string(), true, true);
        let survival = |activated| ("survival".to_string(), activated, false);
        assert_eq!(listed(), [arena.clone(), survival(true)]);

        let toggle = |activate: bool| {
            toggle_item_activation(ToggleItemPayload {
                directory: server.to_string_lossy().to_string(),
                item_type: "world".to_string(),
                file: "survival".to_string(),
                activate,
            })
        };
        toggle(false).unwrap();
        assert_eq!(listed(), [arena, survival(false)]);

        // The drive is gone: nothing is made in its place.
        fs::remove_dir_all(&shared).unwrap();
        let error = toggle(true).unwrap_err();
        assert!(
            error.contains("can't open this server's world folder"),
            "{error}"
        );
        assert!(!shared.exists());
        fs::create_dir_all(&shared).unwrap();
        toggle(true).unwrap();
        assert!(shared.join("survival").join("level.dat").is_file());
    }

    #[test]
    fn world_container_in_bukkit_yml_counts_only_where_the_server_reads_it() {
        // BUG-047. Spigot has ignored it since 1.16 (SPIGOT-5824).
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("bukkit.yml"),
            "settings:\n  world-container: worlds\n",
        )
        .unwrap();
        assert_eq!(active_root(dir.path(), "world"), Path::new(""));
        for (provider, version, container) in [
            ("paper", "1.21.4", "worlds"),
            ("purpur", "1.21.4", "worlds"),
            ("folia", "1.21.4", "worlds"),
            ("spigot", "1.15.2", "worlds"),
            ("spigot", "1.8.8", "worlds"),
            ("spigot", "1.16.1", ""),
            ("spigot", "1.21.4", ""),
            ("spigot", "26.1", ""),
            ("spigot", "", ""),
            ("vanilla", "1.21.4", ""),
            ("fabric", "1.21.4", ""),
        ] {
            write_server(dir.path(), provider, version, &[]);
            assert_eq!(
                active_root(dir.path(), "world"),
                Path::new(container),
                "{provider} {version}"
            );
        }
    }

    #[test]
    fn a_world_container_in_paper_global_yml_replaces_bukkit_yml() {
        // BUG-047. Paper 26.4 merged bukkit.yml into config/paper-global.yml.
        let dir = tempfile::tempdir().unwrap();
        write_server(dir.path(), "paper", "26.4", &[]);
        fs::create_dir_all(dir.path().join("config")).unwrap();
        let global = dir.path().join("config").join("paper-global.yml");
        fs::write(
            &global,
            "_version: 40\nmisc:\n  chat-threads:\n    chat-executor-core-size: -1\n  world-container: worlds\n",
        )
        .unwrap();
        assert_eq!(active_root(dir.path(), "world"), Path::new("worlds"));

        // A bukkit.yml put back after the merge is ignored.
        fs::write(
            dir.path().join("bukkit.yml"),
            "settings:\n  world-container: stale\n",
        )
        .unwrap();
        assert_eq!(active_root(dir.path(), "world"), Path::new("worlds"));

        // Older Paper has the file without the key.
        fs::write(&global, "misc:\n  max-joins-per-tick: 5\n").unwrap();
        assert_eq!(active_root(dir.path(), "world"), Path::new("stale"));
    }

    #[test]
    fn the_world_container_launch_flag_wins() {
        // BUG-047
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("bukkit.yml"),
            "settings:\n  world-container: worlds\n",
        )
        .unwrap();
        for (provider, flags, container) in [
            ("paper", &["--nogui", "--universe", "flag"][..], "flag"),
            ("paper", &["--universe=flag"], "flag"),
            ("paper", &["--world-container", "flag"], "flag"),
            ("paper", &["--world-dir=flag"], "flag"),
            ("paper", &["-W", "flag"], "flag"),
            ("paper", &["-Wflag"], "flag"),
            ("paper", &["-W=flag"], "flag"),
            ("spigot", &["--world-container", "flag"], "flag"),
            // `-w` and `--world` name the world, not its container.
            ("paper", &["-w", "flag", "--world", "flag"], "worlds"),
            ("vanilla", &["--universe", "flag"], "flag"),
            ("fabric", &["--universe=flag"], "flag"),
            // Only Bukkit has the other spellings.
            ("vanilla", &["--world-container", "flag"], ""),
        ] {
            write_server(dir.path(), provider, "1.21.4", flags);
            assert_eq!(
                active_root(dir.path(), "world"),
                Path::new(container),
                "{provider} {flags:?}"
            );
        }
    }

    #[test]
    fn a_level_name_is_resolved_from_the_world_container() {
        // BUG-047
        let dir = tempfile::tempdir().unwrap();
        write_server(dir.path(), "paper", "1.21.4", &["--universe", "worlds"]);
        for (level_name, level) in [
            ("sub/world", "worlds/sub/world"),
            // Out of the container, but still in the server folder.
            ("../survival", "survival"),
            ("../../elsewhere", "worlds/world"),
            ("/abs/world", "worlds/world"),
        ] {
            write_level_name(dir.path(), level_name);
            assert_eq!(
                active_root(dir.path(), "datapack"),
                Path::new(level).join("datapacks"),
                "level-name={level_name}"
            );
        }
    }

    #[test]
    fn toggling_a_world_moves_it_out_of_and_back_into_the_container() {
        // BUG-047
        let dir = tempfile::tempdir().unwrap();
        write_server(dir.path(), "paper", "1.21.4", &["--universe", "worlds"]);
        let active = dir.path().join("worlds").join("survival");
        fs::create_dir_all(&active).unwrap();
        fs::write(active.join("level.dat"), b"nbt").unwrap();
        let toggle = |activate: bool| {
            toggle_item_activation(ToggleItemPayload {
                directory: dir.path().to_string_lossy().to_string(),
                item_type: "world".to_string(),
                file: "survival".to_string(),
                activate,
            })
        };

        toggle(false).unwrap();
        assert!(!active.exists());
        let inactive = dir.path().join("inactive").join("worlds").join("survival");
        assert!(inactive.join("level.dat").exists());

        toggle(true).unwrap();
        assert!(active.join("level.dat").exists());
        assert!(!inactive.exists());
    }
}
