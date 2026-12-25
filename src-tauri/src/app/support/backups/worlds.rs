//! The worlds a backup covers, and where a restore puts them. A server can keep
//! its worlds in a world container instead of the server folder, so a backup
//! holds two sets: the folders from the server folder at its top level, and the
//! ones from the container in `CONTAINER_DIR`.

use super::metadata::read_backup_metadata;
use super::sources::{CONFIG_SCOPE_DIR, canonicalized_path};
use crate::app::support::world_folders::{is_same_folder, server_world_container};
use crate::app::support::world_folders_in;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The folder inside a backup that holds the world container's worlds.
pub(super) const CONTAINER_DIR: &str = "mserve-world-container";

/// The world container the server uses now.
pub(super) fn current_world_container(directory: &Path) -> Option<PathBuf> {
    server_world_container(directory, |file| directory.join(file))
}

/// The container the server will use once `backup` is restored, since the
/// restore can bring back the config files that choose it.
fn world_container_after_restore(directory: &Path, backup: &Path) -> Option<PathBuf> {
    server_world_container(directory, |file| {
        let restored = backup.join(file);
        // A restore replaces config/ as a whole and the other files one by one.
        let replaced = if Path::new(file).starts_with(CONFIG_SCOPE_DIR) {
            backup.join(CONFIG_SCOPE_DIR).is_dir()
        } else {
            restored.is_file()
        };
        if replaced {
            restored
        } else {
            directory.join(file)
        }
    })
}

/// The world folders a backup copies: the ones in the server folder and the
/// ones in the world container.
pub(super) fn server_world_folders(directory: &Path) -> Vec<PathBuf> {
    let mut worlds = world_folders_in(directory);
    if let Some(container) = current_world_container(directory) {
        worlds.extend(world_folders_in(&container));
    }
    // A container above the server folder must not copy the server into itself.
    worlds.retain(|world| !holds_server_folder(directory, world));
    worlds
}

fn holds_server_folder(directory: &Path, folder: &Path) -> bool {
    canonicalized_path(folder).is_some_and(|folder| {
        canonicalized_path(directory).is_some_and(|directory| directory.starts_with(folder))
    })
}

/// Where a source goes inside a backup. Everything comes from directly inside
/// the server folder, except the worlds of the world container.
pub(super) fn path_in_backup(directory: &Path, source: &Path) -> Option<PathBuf> {
    let name = source.file_name()?;
    Some(if source.parent() == Some(directory) {
        PathBuf::from(name)
    } else {
        Path::new(CONTAINER_DIR).join(name)
    })
}

/// Whether a backup folder holds any worlds.
pub(super) fn backup_holds_worlds(backup: &Path) -> bool {
    !world_folders_in(backup).is_empty()
        || !world_folders_in(&backup.join(CONTAINER_DIR)).is_empty()
}

/// Fails when the world container can't be read, so worlds are never silently
/// left out of a backup or restored into a folder that isn't really there. A
/// container inside the server folder that doesn't exist yet is fine: it holds
/// nothing, and the server or a restore creates it.
pub(super) fn ensure_container_reachable(directory: &Path, container: &Path) -> Result<(), String> {
    let Err(err) = fs::read_dir(container) else {
        return Ok(());
    };
    // A link whose target is gone (an unplugged drive) is not a new folder.
    let is_broken_link = container
        .ancestors()
        .take_while(|path| *path != directory)
        .any(|path| path.symlink_metadata().is_ok() && !path.exists());
    if err.kind() == io::ErrorKind::NotFound && container.starts_with(directory) && !is_broken_link
    {
        return Ok(());
    }
    Err(format!(
        "mserve can't open this server's world folder ({}). Reconnect its drive or fix the world container setting, then try again.",
        container.display()
    ))
}

/// The world folders restoring `backup` writes, as (folder in the backup,
/// destination). The worlds the server was using when the backup was taken go
/// where it keeps its worlds after the restore. Worlds that lay unused in the
/// server folder go back there. Fails, before anything is changed, when a
/// destination can't be used safely.
pub(super) fn world_restore_plan(
    directory: &Path,
    backup: &Path,
) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let at_top = world_folders_in(backup);
    let contained = world_folders_in(&backup.join(CONTAINER_DIR));
    let used_container = read_backup_metadata(backup).and_then(|value| value.used_world_container);
    // (worlds the server was using, worlds that go back to the server folder)
    let (in_use, beside) = match used_container {
        Some(true) => (contained, at_top),
        // Anything in CONTAINER_DIR here is a safety copy of a folder another
        // restore replaced. It stays in the backup.
        Some(false) => (at_top, vec![]),
        None if !contained.is_empty() => (contained, at_top),
        // Older backups only ever copied from the server folder.
        None => (vec![], at_top),
    };

    let after = world_container_after_restore(directory, backup);
    if !in_use.is_empty()
        && let (Some(now), Some(then)) = (current_world_container(directory), &after)
        && !is_same_folder(&now, then)
    {
        return Err(format!(
            "This backup's settings keep the worlds in {}, but the server now keeps them in {}. Change the world container setting back, then restore.",
            then.display(),
            now.display()
        ));
    }
    if !in_use.is_empty()
        && let Some(container) = &after
    {
        ensure_container_reachable(directory, container)?;
    }

    let target = after.as_deref().unwrap_or(directory);
    // The worlds in use come last, so they win when both land on one folder.
    let plan = beside
        .into_iter()
        .map(|world| (world, directory))
        .chain(in_use.into_iter().map(|world| (world, target)))
        .filter_map(|(world, base)| {
            let destination = base.join(world.file_name()?);
            Some((world, destination))
        })
        .collect::<Vec<_>>();
    if plan
        .iter()
        .any(|(_, destination)| holds_server_folder(directory, destination))
    {
        return Err(
            "Restoring would replace the server folder with a world from this backup. Check the world container setting."
                .to_string(),
        );
    }
    Ok(plan)
}
