use super::super::{ScannedDatapack, ScannedPlugin, ScannedWorld, UnbackedWorlds};
use super::content_meta::read_content_meta;
use super::world_folders::{
    SubfolderWorlds, level_directory, level_name, nested_level_folders, subfolder_worlds,
    without_dots, worlds_directory,
};
use std::collections::HashMap;
use std::fs;
use std::net::{IpAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

pub(in crate::app) fn to_alpha_prefix(value: &str) -> Option<String> {
    let mut output = String::new();
    for ch in value.chars() {
        if ch.is_ascii_alphabetic() || ch == '_' {
            output.push(ch);
        } else {
            break;
        }
    }

    if output.is_empty() {
        None
    } else {
        Some(output)
    }
}

pub(in crate::app) fn infer_plugin_name(file_name: &str, explicit: bool) -> Option<String> {
    let without_ext = file_name.strip_suffix(".jar").unwrap_or(file_name);
    if explicit {
        return Some(without_ext.to_string());
    }

    if let Some(prefix) = to_alpha_prefix(without_ext) {
        return Some(prefix);
    }

    let first = without_ext
        .split(|ch: char| ch == '-' || ch == '_' || ch == ' ' || ch.is_ascii_digit())
        .find(|segment| !segment.is_empty())
        .unwrap_or(without_ext);

    if first.is_empty() {
        None
    } else {
        Some(first.to_string())
    }
}

pub(in crate::app) fn infer_datapack_name(file_name: &str, explicit: bool) -> Option<String> {
    let base = file_name.strip_suffix(".zip").unwrap_or(file_name);
    if explicit {
        return Some(base.to_string());
    }

    let normalized = base
        .chars()
        .map(|ch| if ch.is_ascii_alphabetic() { ch } else { ' ' })
        .collect::<String>()
        .replace("MC", "")
        .split_whitespace()
        .collect::<Vec<&str>>()
        .join(" ");

    if normalized.is_empty() {
        Some(base.to_string())
    } else {
        Some(normalized)
    }
}

pub(in crate::app) fn resolve_local_ip() -> Option<String> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let local_addr = socket.local_addr().ok()?;

    match local_addr.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() => Some(ip.to_string()),
        IpAddr::V6(ip) if !ip.is_loopback() => Some(ip.to_string()),
        _ => None,
    }
}

/// Fetches the machine's public (internet-facing) IP from an external service.
/// Returns `None` if the request fails or the response cannot be parsed.
pub(in crate::app) fn resolve_public_ip() -> Option<String> {
    let client = super::http_client(Duration::from_secs(6)).ok()?;
    let response = client.get("https://api.ipify.org").send().ok()?;
    if !response.status().is_success() {
        return None;
    }
    let text = response.text().ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.to_string())
}

/// Total size of a file or directory tree. Symlinks are not followed (a link
/// back into the tree would otherwise be re-walked until the OS gives up, and a
/// link to another disk isn't this server's storage).
pub(in crate::app) fn path_size_bytes(path: &Path) -> u64 {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return 0;
    };

    if metadata.is_file() {
        return metadata.len();
    }

    if !metadata.is_dir() {
        return 0;
    }

    let mut total = 0_u64;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            total = total.saturating_add(path_size_bytes(&entry.path()));
        }
    }

    total
}

/// When `path` landed in the server folder, in ms since the Unix epoch. Prefers
/// the creation time: a copy keeps the source's modified time on Windows, while
/// a move between the active and inactive folders keeps both. Falls back to the
/// modified time where the filesystem has no creation time.
fn added_at_millis(metadata: &fs::Metadata) -> Option<u64> {
    let time = metadata.created().or_else(|_| metadata.modified()).ok()?;
    let millis = time.duration_since(UNIX_EPOCH).ok()?.as_millis();
    u64::try_from(millis).ok()
}

/// Walks `dir`, handing each entry's path + file name to `make`. `make` returns
/// `Some(item)` to keep the entry (applying its own type-specific filter) or
/// `None` to skip it. Missing/non-directory paths are silently ignored.
fn read_dir_items<T>(
    dir: &Path,
    activated: bool,
    into: &mut Vec<T>,
    mut make: impl FnMut(&Path, &str, bool) -> Option<T>,
) {
    if !dir.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if let Some(item) = make(&path, file_name, activated) {
            into.push(item);
        }
    }
}

/// De-duplicates scanned items by lowercased file name (preferring an activated
/// copy over an inactive one) and returns them sorted by that key.
fn dedup_by_file<T>(
    items: Vec<T>,
    file_of: impl Fn(&T) -> &str,
    is_activated: impl Fn(&T) -> bool,
) -> Vec<T> {
    let mut deduped: HashMap<String, T> = HashMap::new();
    for item in items {
        let key = file_of(&item).to_lowercase();
        if deduped.get(&key).is_some_and(&is_activated) {
            continue;
        }
        deduped.insert(key, item);
    }

    let mut result: Vec<T> = deduped.into_values().collect();
    result.sort_by_key(|item| file_of(item).to_lowercase());
    result
}

/// Shared lister for jar-based content slots (plugins in `plugins/`, mods in
/// `mods/`). `meta_key` selects the sidecar section holding catalog provenance.
fn list_jar_items(
    directory: &Path,
    explicit: bool,
    active_dir: &str,
    meta_key: &str,
) -> Vec<ScannedPlugin> {
    let content_meta = read_content_meta(directory);
    let item_meta = content_meta.items.get(meta_key);

    let mut items = vec![];
    let read = |dir: PathBuf, activated: bool, into: &mut Vec<ScannedPlugin>| {
        read_dir_items(&dir, activated, into, |path, file_name, activated| {
            if !path.is_file()
                || !Path::new(file_name)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"))
            {
                return None;
            }
            let meta = item_meta.and_then(|entries| entries.get(file_name));
            let metadata = fs::metadata(path).ok();
            Some(ScannedPlugin {
                name: meta
                    .map(|item| item.name.clone())
                    .filter(|name| !name.is_empty())
                    .or_else(|| infer_plugin_name(file_name, explicit)),
                file: file_name.to_string(),
                url: meta
                    .map(|item| item.page_url.clone())
                    .filter(|url| !url.is_empty()),
                size: metadata.as_ref().map(fs::Metadata::len),
                activated,
                source: meta
                    .map(|item| item.source.clone())
                    .filter(|source| !source.is_empty()),
                added_at: metadata.as_ref().and_then(added_at_millis),
            })
        });
    };

    read(directory.join(active_dir), true, &mut items);
    read(
        directory.join("inactive").join(active_dir),
        false,
        &mut items,
    );

    dedup_by_file(items, |item| &item.file, |item| item.activated)
}

pub(in crate::app) fn list_plugins(directory: &Path, explicit: bool) -> Vec<ScannedPlugin> {
    list_jar_items(directory, explicit, "plugins", "plugin")
}

pub(in crate::app) fn list_mods(directory: &Path, explicit: bool) -> Vec<ScannedPlugin> {
    list_jar_items(directory, explicit, "mods", "mod")
}

/// Whether a directory named `name` counts as a world: a default world folder
/// name, or any folder holding a level.dat. The world scan, the backup snapshot
/// and the backup restore all test folders with this rule, so a world a backup
/// copies is also restored.
pub(in crate::app) fn is_world_folder(path: &Path, name: &str) -> bool {
    path.is_dir()
        && (["world", "world_nether", "world_the_end"]
            .iter()
            .any(|default| name.eq_ignore_ascii_case(default))
            || path.join("level.dat").exists())
}

/// The world folders directly in `directory`.
pub(in crate::app) fn world_folders_in(directory: &Path) -> Vec<PathBuf> {
    let mut worlds = vec![];
    if let Ok(entries) = fs::read_dir(directory) {
        for entry in entries.flatten() {
            let path = entry.path();
            if is_world_folder(&path, &entry.file_name().to_string_lossy()) {
                worlds.push(path);
            }
        }
    }
    worlds
}

/// The server's level folders that lie in a subfolder of `base` (the server
/// folder or the world container), as `level-name=maps/survival` puts them, each
/// with its path relative to `base`. [`world_folders_in`] doesn't see them; one
/// inside a world folder directly in `base` is left to that world.
pub(in crate::app) fn nested_level_worlds(
    directory: &Path,
    base: &Path,
) -> Vec<(PathBuf, PathBuf)> {
    nested_level_folders(&level_name(directory, directory))
        .into_iter()
        .filter_map(|relative| {
            let path = base.join(&relative);
            let name = path.file_name()?.to_string_lossy().into_owned();
            let outer = relative.components().next()?.as_os_str();
            (is_world_folder(&path, &name)
                && !is_world_folder(&base.join(outer), &outer.to_string_lossy()))
            .then_some((relative, path))
        })
        .collect()
}

/// A world in a subfolder, as the Worlds tab lists it.
pub(in crate::app) struct ListedNestedWorld {
    /// Its path below the world folder (`maps/survival`).
    pub(in crate::app) name: String,
    pub(in crate::app) path: PathBuf,
    /// One of the level's own folders (`level-name=maps/survival`).
    pub(in crate::app) is_level: bool,
    pub(in crate::app) backed_up: bool,
}

/// The worlds in subfolders the Worlds tab lists: the level's folders, then the
/// others (`subfolder_worlds`). None when the worlds are kept outside the server
/// folder, whose worlds the tab doesn't show.
pub(in crate::app) fn listed_nested_worlds(
    directory: &Path,
    found: &SubfolderWorlds,
) -> Vec<ListedNestedWorld> {
    let base = &found.base;
    if !without_dots(base).starts_with(without_dots(directory)) {
        return vec![];
    }
    let listed =
        |relative: &Path, path: PathBuf, is_level: bool, backed_up: bool| ListedNestedWorld {
            name: slashed(relative),
            path,
            is_level,
            backed_up,
        };
    let level = nested_level_worlds(directory, base)
        .into_iter()
        .map(|(relative, path)| listed(&relative, path, true, true));
    let live = found
        .live
        .iter()
        .map(|relative| listed(relative, base.join(relative), false, true));
    let unprotected = found
        .unprotected
        .iter()
        .map(|relative| listed(relative, base.join(relative), false, false));
    level.chain(live).chain(unprotected).collect()
}

fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// What a backup of the worlds leaves out, for the Backups tab to say.
pub(in crate::app) fn unbacked_worlds(found: &SubfolderWorlds) -> UnbackedWorlds {
    let mut folders = found
        .unprotected
        .iter()
        .map(|world| slashed(world))
        .chain(
            found
                .copies
                .iter()
                .chain(&found.linked)
                .map(|folder| format!("{}/", slashed(folder))),
        )
        .collect::<Vec<_>>();
    folders.sort();
    UnbackedWorlds {
        folders,
        incomplete: found.gave_up,
    }
}

pub(in crate::app) fn list_worlds(directory: &Path) -> Vec<ScannedWorld> {
    list_worlds_with(directory, &subfolder_worlds(directory))
}

/// `list_worlds` for a caller that has already searched the subfolders.
pub(in crate::app) fn list_worlds_with(
    directory: &Path,
    found: &SubfolderWorlds,
) -> Vec<ScannedWorld> {
    let mut worlds = vec![];
    let read =
        |dir: PathBuf, activated: bool, use_detection: bool, into: &mut Vec<ScannedWorld>| {
            read_dir_items(&dir, activated, into, |path, name, activated| {
                if !path.is_dir() {
                    return None;
                }
                if use_detection && !is_world_folder(path, name) {
                    return None;
                }
                Some(ScannedWorld {
                    name: Some(name.to_string()),
                    file: name.to_string(),
                    path: path.to_string_lossy().into_owned(),
                    size: Some(path_size_bytes(path)),
                    activated,
                    added_at: fs::metadata(path).ok().as_ref().and_then(added_at_millis),
                    not_backed_up: false,
                })
            });
        };

    read(worlds_directory(directory), true, true, &mut worlds);
    read(
        directory.join("inactive").join("worlds"),
        false,
        false,
        &mut worlds,
    );
    worlds.extend(
        listed_nested_worlds(directory, found)
            .into_iter()
            .map(|world| ScannedWorld {
                name: Some(world.name.clone()),
                file: world.name,
                size: Some(path_size_bytes(&world.path)),
                added_at: fs::metadata(&world.path)
                    .ok()
                    .as_ref()
                    .and_then(added_at_millis),
                path: world.path.to_string_lossy().into_owned(),
                activated: true,
                not_backed_up: !world.backed_up,
            }),
    );

    dedup_by_file(worlds, |world| &world.file, |world| world.activated)
}

pub(in crate::app) fn list_datapacks(directory: &Path, explicit: bool) -> Vec<ScannedDatapack> {
    let content_meta = read_content_meta(directory);
    let datapack_meta = content_meta.items.get("datapack");

    let mut datapacks = vec![];
    let read = |dir: PathBuf, activated: bool, into: &mut Vec<ScannedDatapack>| {
        read_dir_items(&dir, activated, into, |path, file_name, activated| {
            let is_zip = path.extension().and_then(|ext| ext.to_str()) == Some("zip");
            if !(path.is_dir() || is_zip) {
                return None;
            }
            let meta = datapack_meta.and_then(|entries| entries.get(file_name));
            Some(ScannedDatapack {
                name: meta
                    .map(|item| item.name.clone())
                    .filter(|name| !name.is_empty())
                    .or_else(|| infer_datapack_name(file_name, explicit)),
                file: file_name.to_string(),
                path: path.to_string_lossy().into_owned(),
                url: meta
                    .map(|item| item.page_url.clone())
                    .filter(|url| !url.is_empty()),
                size: Some(path_size_bytes(path)),
                activated,
                source: meta
                    .map(|item| item.source.clone())
                    .filter(|source| !source.is_empty()),
                added_at: fs::metadata(path).ok().as_ref().and_then(added_at_millis),
            })
        });
    };

    read(
        level_directory(directory).join("datapacks"),
        true,
        &mut datapacks,
    );
    read(
        directory.join("inactive").join("datapacks"),
        false,
        &mut datapacks,
    );

    dedup_by_file(
        datapacks,
        |datapack| &datapack.file,
        |datapack| datapack.activated,
    )
}

#[cfg(test)]
mod tests {
    use super::super::content_meta::{ContentItemMeta, record_content_meta};
    use super::super::testkit::write_server;
    use super::*;

    fn modrinth_meta(name: &str) -> ContentItemMeta {
        ContentItemMeta {
            name: name.to_string(),
            project_id: "proj".to_string(),
            version_id: "ver".to_string(),
            page_url: format!("https://modrinth.com/plugin/{}", name.to_lowercase()),
            source: "modrinth".to_string(),
        }
    }

    #[test]
    fn jar_items_report_their_source_and_added_time() {
        let dir = tempfile::tempdir().unwrap();
        let plugins = dir.path().join("plugins");
        fs::create_dir_all(&plugins).unwrap();
        fs::write(plugins.join("worldedit.jar"), b"jar").unwrap();
        fs::write(plugins.join("handmade.jar"), b"jar!").unwrap();
        record_content_meta(
            dir.path(),
            "plugin",
            "worldedit.jar",
            modrinth_meta("WorldEdit"),
        )
        .unwrap();

        let items = list_plugins(dir.path(), false);
        let by_file = |file: &str| items.iter().find(|item| item.file == file).unwrap();

        let catalog = by_file("worldedit.jar");
        assert_eq!(catalog.source.as_deref(), Some("modrinth"));
        assert_eq!(catalog.name.as_deref(), Some("WorldEdit"));
        assert!(catalog.added_at.is_some_and(|millis| millis > 0));

        let manual = by_file("handmade.jar");
        assert_eq!(manual.source, None);
        assert_eq!(manual.size, Some(4));
        assert!(manual.added_at.is_some());
    }

    #[test]
    fn datapacks_report_size_and_source() {
        let dir = tempfile::tempdir().unwrap();
        let datapacks = dir.path().join("world").join("datapacks");
        let folder_pack = datapacks.join("terrain");
        fs::create_dir_all(&folder_pack).unwrap();
        fs::write(folder_pack.join("pack.mcmeta"), b"{}").unwrap();
        fs::write(datapacks.join("tweaks.zip"), b"zipdata").unwrap();
        record_content_meta(
            dir.path(),
            "datapack",
            "tweaks.zip",
            modrinth_meta("Tweaks"),
        )
        .unwrap();

        let items = list_datapacks(dir.path(), false);
        let by_file = |file: &str| items.iter().find(|item| item.file == file).unwrap();

        assert_eq!(by_file("tweaks.zip").source.as_deref(), Some("modrinth"));
        assert_eq!(by_file("tweaks.zip").size, Some(7));
        assert_eq!(by_file("terrain").source, None);
        assert_eq!(by_file("terrain").size, Some(2));
    }

    #[test]
    fn datapacks_are_listed_from_the_level_name_world() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("server.properties"),
            "level-name=survival\n",
        )
        .unwrap();
        let datapacks = dir.path().join("survival").join("datapacks");
        fs::create_dir_all(&datapacks).unwrap();
        fs::write(datapacks.join("pack.zip"), b"zip").unwrap();
        // A leftover `world` folder the server no longer loads.
        let stray = dir.path().join("world").join("datapacks");
        fs::create_dir_all(&stray).unwrap();
        fs::write(stray.join("stale.zip"), b"zip").unwrap();

        let items = list_datapacks(dir.path(), false);

        assert_eq!(
            items
                .iter()
                .map(|item| item.file.as_str())
                .collect::<Vec<_>>(),
            ["pack.zip"]
        );
        assert!(items[0].activated);
        assert_eq!(
            std::path::PathBuf::from(&items[0].path),
            datapacks.join("pack.zip")
        );
    }

    #[test]
    fn worlds_are_listed_from_the_world_container() {
        // BUG-047
        let dir = tempfile::tempdir().unwrap();
        write_server(dir.path(), "paper", "1.21.4", &[]);
        fs::write(
            dir.path().join("bukkit.yml"),
            "settings:\n  world-container: worlds\n",
        )
        .unwrap();
        let live = dir.path().join("worlds").join("survival");
        fs::create_dir_all(&live).unwrap();
        fs::write(live.join("level.dat"), b"nbt").unwrap();
        // Left in the root, where the server no longer looks.
        fs::create_dir_all(dir.path().join("world")).unwrap();
        fs::create_dir_all(dir.path().join("inactive").join("worlds").join("old")).unwrap();

        let worlds = list_worlds(dir.path());
        let found: Vec<_> = worlds
            .iter()
            .map(|world| (world.file.as_str(), world.activated))
            .collect();

        assert_eq!(found, [("old", false), ("survival", true)]);
        assert_eq!(PathBuf::from(&worlds[1].path), live);
    }

    #[test]
    fn a_level_in_a_subfolder_is_listed_with_its_dimension_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("server.properties"), "level-name=maps/survival\n").unwrap();
        for name in ["survival", "survival_nether", "arena"] {
            let world = root.join("maps").join(name);
            fs::create_dir_all(&world).unwrap();
            fs::write(world.join("level.dat"), b"x").unwrap();
        }

        let mut files = list_worlds(root)
            .into_iter()
            .map(|world| world.file)
            .collect::<Vec<_>>();
        files.sort();

        // Beside the level, a plugin's world is listed too.
        assert_eq!(
            files,
            ["maps/arena", "maps/survival", "maps/survival_nether"]
        );
    }

    #[test]
    fn worlds_in_subfolders_are_listed_and_the_ones_backups_skip_are_named() {
        let dir = tempfile::tempdir().unwrap();
        for folder in [
            "world",
            "maps/arena",
            "saves/monday/world",
            "backups/2026-01-01/world",
        ] {
            fs::create_dir_all(dir.path().join(folder)).unwrap();
            fs::write(dir.path().join(folder).join("level.dat"), "nbt").unwrap();
        }

        let found = subfolder_worlds(dir.path());
        let listed = list_worlds_with(dir.path(), &found)
            .into_iter()
            .map(|world| (world.file, world.not_backed_up))
            .collect::<Vec<_>>();
        let unbacked = unbacked_worlds(&found);

        assert_eq!(
            listed,
            [
                ("maps/arena".to_string(), false),
                ("saves/monday/world".to_string(), true),
                ("world".to_string(), false),
            ]
        );
        assert_eq!(unbacked.folders, ["backups/", "saves/monday/world"]);
        assert!(!unbacked.incomplete);
    }
}
