//! The worlds a backup covers, and where a restore puts them. A server can keep
//! its worlds in a world container instead of the server folder, so a backup
//! holds two sets: the folders from the server folder at its top level, and the
//! ones from the container in `CONTAINER_DIR`.
//!
//! Worlds in subfolders (a `level-name` of `maps/survival` with its dimension
//! folders, or a multi-world plugin's `maps/arena`) are copied to the same
//! relative path and recorded in the backup's metadata (`level_worlds`), since a
//! backup's other subfolders aren't worlds.

use super::detect_backup_contents;
use super::metadata::read_backup_metadata;
use super::sources::{CONFIG_SCOPE_DIR, canonicalized_path};
use crate::app::SkippedWorlds;
use crate::app::support::world_folders::{
    is_nested_world_path, is_same_folder, level_name, server_world_container, without_dots,
};
use crate::app::support::{
    nested_level_worlds, subfolder_worlds, world_folders_in, worlds_below,
};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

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
/// ones in the world container, plus the server's worlds in subfolders.
pub(super) fn server_world_folders(directory: &Path) -> Vec<PathBuf> {
    let mut worlds = world_folders_in(directory);
    if let Some(container) = current_world_container(directory) {
        worlds.extend(world_folders_in(&container));
    }
    worlds.extend(
        nested_sources(directory)
            .into_iter()
            .map(|level| level.source),
    );
    // A container above the server folder must not copy the server into itself.
    worlds.retain(|world| !holds_server_folder(directory, world));
    worlds
}

/// A world folder in a subfolder, with the path it has inside a backup.
pub(super) struct NestedSource {
    pub(super) source: PathBuf,
    pub(super) in_backup: PathBuf,
}

/// Where a world folder at `relative` below `base` goes inside a backup.
fn nested_path_in_backup(directory: &Path, base: &Path, relative: &Path) -> PathBuf {
    if base == directory {
        relative.to_path_buf()
    } else {
        Path::new(CONTAINER_DIR).join(relative)
    }
}

/// The server's worlds that lie in subfolders now: the level's folders, and the
/// others `subfolder_worlds` takes for live ones.
pub(super) fn nested_sources(directory: &Path) -> Vec<NestedSource> {
    let base = current_world_container(directory).unwrap_or_else(|| directory.to_path_buf());
    let others = subfolder_worlds(directory)
        .live
        .into_iter()
        .map(|relative| {
            let source = base.join(&relative);
            (relative, source)
        });
    nested_level_worlds(directory, &base)
        .into_iter()
        .chain(others)
        .map(|(relative, source)| NestedSource {
            in_backup: nested_path_in_backup(directory, &base, &relative),
            source,
        })
        .collect()
}

/// Fails when the level holds a world that no backup source covers (an absolute
/// `level-name`, or one that climbs out with `..`), so a backup never succeeds
/// without the main world.
pub(super) fn ensure_level_is_covered(directory: &Path) -> Result<(), String> {
    let base = current_world_container(directory).unwrap_or_else(|| directory.to_path_buf());
    let level = level_name(directory, directory);
    let folder = without_dots(&base.join(&level));
    if !folder.join("level.dat").exists() {
        return Ok(());
    }
    let covered = canonicalized_path(&folder).is_some_and(|folder| {
        server_world_folders(directory)
            .iter()
            .any(|world| canonicalized_path(world).is_some_and(|world| folder.starts_with(world)))
    });
    if covered {
        return Ok(());
    }
    Err(format!(
        "mserve can't back up this server's main world (level-name is \"{level}\"): it isn't in a folder mserve copies. Set level-name to a folder inside the server's world folder, or take worlds out of the backup contents."
    ))
}

fn holds_server_folder(directory: &Path, folder: &Path) -> bool {
    canonicalized_path(folder).is_some_and(|folder| {
        canonicalized_path(directory).is_some_and(|directory| directory.starts_with(folder))
    })
}

/// Where a source goes inside a backup. Everything comes from directly inside
/// the server folder, except the worlds of the world container and the `nested`
/// level folders.
pub(super) fn path_in_backup(
    directory: &Path,
    source: &Path,
    nested: &[NestedSource],
) -> Option<PathBuf> {
    if let Some(level) = nested.iter().find(|level| level.source == source) {
        return Some(level.in_backup.clone());
    }
    let name = source.file_name()?;
    Some(if source.parent() == Some(directory) {
        PathBuf::from(name)
    } else {
        Path::new(CONTAINER_DIR).join(name)
    })
}

/// A world folder inside a backup, with its path relative to the folder worlds
/// are kept in.
struct BackupWorld {
    path: PathBuf,
    relative: PathBuf,
}

/// The worlds a backup took from the server folder, and from the container.
fn backup_worlds(backup: &Path) -> (Vec<BackupWorld>, Vec<BackupWorld>) {
    let direct = |root: &Path| {
        world_folders_in(root)
            .into_iter()
            .filter_map(|path| {
                let relative = PathBuf::from(path.file_name()?);
                Some(BackupWorld { path, relative })
            })
            .collect::<Vec<_>>()
    };
    let mut at_top = direct(backup);
    let mut contained = direct(&backup.join(CONTAINER_DIR));
    let recorded = read_backup_metadata(backup).map_or_else(Vec::new, |value| value.level_worlds);
    for entry in recorded {
        // The metadata is a file on disk: only a safe path counts.
        let entry = Path::new(&entry);
        let (worlds, relative) = match entry.strip_prefix(CONTAINER_DIR) {
            Ok(relative) => (&mut contained, relative),
            Err(_) => (&mut at_top, entry),
        };
        if !is_nested_world_path(relative) {
            continue;
        }
        let path = backup.join(entry);
        // One inside a world listed already is restored with that world.
        if path.is_dir() && !worlds.iter().any(|world| path.starts_with(&world.path)) {
            worlds.push(BackupWorld {
                path,
                relative: relative.to_path_buf(),
            });
        }
    }
    (at_top, contained)
}

/// A restore replaces a folder as a whole. Fails when the one `write` replaces
/// has since become a folder of worlds the backup wouldn't bring back.
fn ensure_no_world_is_lost(write: &WorldWrite) -> Result<(), String> {
    // A world's own subfolders are part of it.
    if write.destination.join("level.dat").is_file() {
        return Ok(());
    }
    let lost = worlds_below(&write.destination)
        .into_iter()
        .filter(|world| !write.source.join(world).join("level.dat").is_file())
        .map(|world| world.to_string_lossy().replace('\\', "/"))
        .collect::<Vec<_>>();
    if lost.is_empty() {
        return Ok(());
    }
    Err(format!(
        "Nothing was restored. \"{}\" now holds worlds this backup doesn't have ({}), and restoring would delete them. Move them out of that folder, then restore.",
        write.destination.display(),
        lost.join(", ")
    ))
}

/// Whether a backup folder holds any worlds.
pub(super) fn backup_holds_worlds(backup: &Path) -> bool {
    let (at_top, contained) = backup_worlds(backup);
    !at_top.is_empty() || !contained.is_empty()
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

/// Whether `container` lies outside the server folder, where other servers can
/// keep their worlds too.
fn is_outside_server_folder(directory: &Path, container: &Path) -> bool {
    // Followed through links; a folder that doesn't exist yet is judged by name.
    match (canonicalized_path(container), canonicalized_path(directory)) {
        (Some(container), Some(directory)) => !container.starts_with(directory),
        _ => !container.starts_with(directory),
    }
}

/// The server's level name once `backup` is restored: a launch flag, else
/// `level-name` in the server.properties it will have then.
fn level_name_after_restore(directory: &Path, backup: &Path) -> String {
    let properties = if backup.join("server.properties").is_file() {
        backup
    } else {
        directory
    };
    level_name(directory, properties)
}

/// Whether the world at `relative` is the level or one of the two dimension
/// folders Bukkit puts beside it. A level name that is absolute or uses `..`
/// matches nothing.
fn is_own_world(level: &str, relative: &Path) -> bool {
    let level = Path::new(level)
        .components()
        .filter(|part| *part != Component::CurDir)
        .collect::<Vec<_>>();
    let world = relative.components().collect::<Vec<_>>();
    if level.len() != world.len()
        || !level
            .iter()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return false;
    }
    let same = |first: &str, second: &str| {
        if cfg!(windows) {
            first.eq_ignore_ascii_case(second)
        } else {
            first == second
        }
    };
    let (Some((level_last, level_above)), Some((world_last, world_above))) =
        (level.split_last(), world.split_last())
    else {
        return false;
    };
    let text = |part: &Component<'_>| part.as_os_str().to_string_lossy().into_owned();
    level_above
        .iter()
        .zip(world_above)
        .all(|(first, second)| same(&text(first), &text(second)))
        && ["", "_nether", "_the_end"].iter().any(|dimension| {
            same(
                &format!("{}{dimension}", text(level_last)),
                &text(world_last),
            )
        })
}

/// One world folder a restore writes.
pub(super) struct WorldWrite {
    /// The folder in the backup.
    pub(super) source: PathBuf,
    pub(super) destination: PathBuf,
    /// For a world folder in a subfolder: the path the safety snapshot gives
    /// what the write replaces.
    pub(super) safety_path: Option<PathBuf>,
}

/// What restoring a backup does with its worlds.
pub(super) struct WorldRestorePlan {
    /// In the order to write them.
    pub(super) writes: Vec<WorldWrite>,
    pub(super) skipped: Option<SkippedWorlds>,
}

/// The worlds the server was using when the backup was taken go where it keeps
/// its worlds after the restore; outside the server folder, only the server's
/// own are written. Worlds that lay unused in the server folder go back there.
/// Fails, before anything is changed, when a destination can't be used safely.
pub(super) fn world_restore_plan(
    directory: &Path,
    backup: &Path,
) -> Result<WorldRestorePlan, String> {
    let (at_top, contained) = backup_worlds(backup);
    let used_container = read_backup_metadata(backup).and_then(|value| value.used_world_container);
    let container_root = backup.join(CONTAINER_DIR);
    // (worlds the server was using, where the backup keeps them, worlds that go
    // back to the server folder)
    let (in_use, in_use_root, beside) = match used_container {
        Some(true) => (contained, container_root.as_path(), at_top),
        // Anything in CONTAINER_DIR here is a safety copy of a folder another
        // restore replaced. It stays in the backup.
        Some(false) => (at_top, backup, vec![]),
        None if !contained.is_empty() => (contained, container_root.as_path(), at_top),
        // Older backups only ever copied from the server folder.
        None => (vec![], backup, at_top),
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

    let mut in_use = in_use;
    let mut skipped = None;
    if let Some(container) = &after
        && is_outside_server_folder(directory, container)
    {
        let level = level_name_after_restore(directory, backup);
        let (own, others): (Vec<_>, Vec<_>) = in_use
            .into_iter()
            .partition(|world| is_own_world(&level, &world.relative));
        in_use = own;
        if !others.is_empty() {
            let folder = in_use_root.to_string_lossy().into_owned();
            if in_use.is_empty()
                && detect_backup_contents(backup, None)
                    .iter()
                    .all(|item| item == "worlds")
            {
                return Err(format!(
                    "Nothing was restored. The worlds in this backup belong in a folder outside the server folder that other servers may share, and none of them is named after this server's level ({level}). Copy what you need by hand from {folder}."
                ));
            }
            let mut names = others
                .iter()
                .map(|world| world.relative.to_string_lossy().replace('\\', "/"))
                .collect::<Vec<_>>();
            names.sort();
            skipped = Some(SkippedWorlds { names, folder });
        }
    }

    let target = after.as_deref().unwrap_or(directory);
    // The worlds in use come last, so they win when both land on one folder.
    let writes = beside
        .into_iter()
        .map(|world| (world, directory))
        .chain(in_use.into_iter().map(|world| (world, target)))
        .map(|(world, base)| WorldWrite {
            destination: base.join(&world.relative),
            safety_path: (world.relative.components().count() > 1)
                .then(|| nested_path_in_backup(directory, base, &world.relative)),
            source: world.path,
        })
        .collect::<Vec<_>>();
    if writes
        .iter()
        .any(|write| holds_server_folder(directory, &write.destination))
    {
        return Err(
            "Restoring would replace the server folder with a world from this backup. Check the world container setting."
                .to_string(),
        );
    }
    for write in &writes {
        ensure_no_world_is_lost(write)?;
    }
    Ok(WorldRestorePlan { writes, skipped })
}
