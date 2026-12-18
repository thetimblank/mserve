//! Which files a backup copies.

use super::detect_backup_contents;
use crate::app::support::{normalize_backup_scope, path_size_bytes, world_folders_in};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// Loose config files captured by the "configs" backup scope (the `config/`
/// directory — Paper's global config — is captured separately).
pub(super) const CONFIG_SCOPE_FILES: [&str; 9] = [
    "server.properties",
    "bukkit.yml",
    "spigot.yml",
    "paper.yml",
    "ops.json",
    "whitelist.json",
    "banned-players.json",
    "banned-ips.json",
    "permissions.yml",
];
pub(super) const CONFIG_SCOPE_DIR: &str = "config";

/// True when the sources are nothing but readable, empty folder trees (also
/// when there are no sources). A file of any size, a link or an unreadable
/// entry makes it false.
pub(super) fn holds_only_empty_folders(sources: &[(String, Vec<PathBuf>)]) -> bool {
    sources
        .iter()
        .flat_map(|(_, paths)| paths.iter())
        .all(|path| {
            WalkDir::new(path)
                .into_iter()
                .all(|entry| entry.is_ok_and(|entry| entry.file_type().is_dir()))
        })
}

pub(super) fn canonicalized_path(path: &Path) -> Option<PathBuf> {
    dunce::canonicalize(path).ok()
}

/// The source paths a backup with the given scope would copy, grouped by the
/// scope item that contributed them. Scope items with nothing on disk are
/// omitted.
pub(super) fn backup_source_paths(
    directory: &Path,
    scope: &[String],
) -> Vec<(String, Vec<PathBuf>)> {
    let mut groups: Vec<(String, Vec<PathBuf>)> = vec![];

    for item in scope {
        let paths = match item.as_str() {
            // Not `worlds_directory`: a restore puts worlds back in the root.
            "worlds" => world_folders_in(directory),
            "plugins" | "mods" => {
                let root = directory.join(item);
                if root.is_dir() { vec![root] } else { vec![] }
            }
            "configs" => {
                let mut paths = CONFIG_SCOPE_FILES
                    .iter()
                    .map(|file| directory.join(file))
                    .filter(|path| path.is_file())
                    .collect::<Vec<PathBuf>>();
                let config_dir = directory.join(CONFIG_SCOPE_DIR);
                if config_dir.is_dir() {
                    paths.push(config_dir);
                }
                paths
            }
            _ => vec![],
        };

        if !paths.is_empty() {
            groups.push((item.clone(), paths));
        }
    }

    groups
}

/// The sources the pre-restore snapshot must copy: the current scope, every
/// scope item the backup holds (the restore replaces those), and any existing
/// folder a backed-up world will replace even if the world scan doesn't
/// recognize it (e.g. a world that lost its level.dat).
pub(super) fn pre_restore_source_paths(
    directory: &Path,
    scope: &[String],
    backup_directory: &Path,
) -> Vec<(String, Vec<PathBuf>)> {
    // The on-disk layout (not the metadata) is what the restore acts on.
    let mut combined = scope.to_vec();
    combined.extend(detect_backup_contents(backup_directory, None));
    let mut groups = backup_source_paths(directory, &normalize_backup_scope(Some(&combined)));

    let world_index = groups.iter().position(|(item, _)| item == "worlds");
    let mut world_paths = world_index.map_or_else(Vec::new, |index| groups[index].1.clone());
    let captured = groups
        .iter()
        .flat_map(|(_, paths)| paths.iter())
        .filter_map(|path| canonicalized_path(path))
        .collect::<Vec<PathBuf>>();
    for backup_world in world_folders_in(backup_directory) {
        let Some(world_name) = backup_world.file_name() else {
            continue;
        };
        let destination = directory.join(world_name);
        // When in doubt, copy: a duplicate is harmless, a missing copy is data loss.
        if destination.is_dir()
            && canonicalized_path(&destination).is_none_or(|path| !captured.contains(&path))
        {
            world_paths.push(destination);
        }
    }
    match world_index {
        Some(index) => groups[index].1 = world_paths,
        None if !world_paths.is_empty() => groups.insert(0, ("worlds".to_string(), world_paths)),
        None => {}
    }
    groups
}

/// Total on-disk size of the given backup sources.
pub(super) fn sources_size_bytes(sources: &[(String, Vec<PathBuf>)]) -> u64 {
    sources
        .iter()
        .flat_map(|(_, paths)| paths.iter())
        .fold(0_u64, |total, path| {
            total.saturating_add(path_size_bytes(path))
        })
}
