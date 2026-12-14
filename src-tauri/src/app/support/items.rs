use super::super::{ItemActionPayload, ToggleItemPayload};
use super::server_properties::{read_property, unescape_property_value};
use std::fs;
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

/// The folder of the server's main world, where the server loads datapacks
/// from: `level-name` in `server.properties`, or `world` when it is unset. `.`
/// and `..` are resolved lexically, and a value that would leave the server
/// folder (absolute, too many `..`) also falls back to `world`, so item paths
/// always stay under `directory`.
pub(in crate::app) fn level_directory(directory: &Path) -> PathBuf {
    let level_name = read_property(directory, "level-name")
        .and_then(|raw| relative_level_path(&unescape_property_value(&raw)));
    directory.join(level_name.unwrap_or_else(|| PathBuf::from("world")))
}

/// `name` as a non-empty path below the server folder, or `None` when it is
/// absolute or climbs out of it.
fn relative_level_path(name: &str) -> Option<PathBuf> {
    let mut resolved = PathBuf::new();
    for component in Path::new(name).components() {
        match component {
            Component::Normal(part) => resolved.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                if !resolved.pop() {
                    return None;
                }
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    resolved.components().next().is_some().then_some(resolved)
}

pub(in crate::app) fn item_roots(
    directory: &Path,
    item_type: &str,
) -> Result<(PathBuf, PathBuf), String> {
    let inactive_root = directory.join("inactive");
    match item_type {
        "plugin" => Ok((directory.join("plugins"), inactive_root.join("plugins"))),
        "mod" => Ok((directory.join("mods"), inactive_root.join("mods"))),
        "world" => Ok((directory.to_path_buf(), inactive_root.join("worlds"))),
        "datapack" => Ok((
            level_directory(directory).join("datapacks"),
            inactive_root.join("datapacks"),
        )),
        _ => Err("Unsupported item type.".to_string()),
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
    if !is_simple_relative_name(file) {
        return Err("Invalid item path.".to_string());
    }

    let (active_path, inactive_path) =
        resolve_item_locations(&directory, payload.item_type.as_str(), file)?;
    let target = if active_path.exists() {
        active_path
    } else if inactive_path.exists() {
        inactive_path
    } else {
        return Err("Item not found.".to_string());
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

    if let Some(parent) = to_path.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }

    fs::rename(&from_path, &to_path).map_err(|err| err.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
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
}
