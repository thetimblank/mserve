//! Worlds kept in subfolders, as a multi-world plugin puts them (`maps/arena`).
//!
//! A world here is a folder with a `level.dat`, at most two folders deep. It is
//! the server's own (listed and backed up) unless it looks like an archive:
//!
//! - it, or a folder above it, is named like a backup or copy (see
//!   `looks_like_copy`), or holds a whole server: named, not backed up;
//! - it is reached through a link: named, not backed up (links aren't followed;
//!   one is only looked into far enough to tell that it holds a world);
//! - its folder name is that of another world (backup plugins keep the name), so
//!   the original can't be told from the copy: listed, not backed up;
//! - the server keeps its worlds outside its own folder, where other servers may
//!   keep theirs and a restore writes only the level: not backed up. A folder
//!   holding a server there is another server, and isn't looked into.
//!
//! Folders mserve or the server fill themselves, hidden folders and worlds (their
//! dimensions aren't worlds) are never looked into.

use super::{
    OWNED_FOLDERS, level_name, nested_level_folders, server_world_container, without_dots,
};
use crate::app::support::is_world_folder;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Folders directly in the server's world folder that a server or proxy fills
/// with its own files.
const SERVER_FOLDERS: [&str; 6] = [
    "libraries",
    "versions",
    "cache",
    "logs",
    "crash-reports",
    "bundler",
];
/// The deepest a world is looked for: `worlds/minigames/arena`.
const MAX_DEPTH: usize = 3;
/// The most folders one search opens. It runs on every content scan.
const MAX_FOLDERS_READ: usize = 3000;

#[derive(Debug, Default)]
pub(in crate::app) struct SubfolderWorlds {
    /// The folder the paths below are relative to: where the server keeps its
    /// worlds.
    pub(in crate::app) base: PathBuf,
    /// The server's own: backed up.
    pub(in crate::app) live: Vec<PathBuf>,
    /// Worlds that aren't backed up: a name another world has, or a world folder
    /// outside the server folder.
    pub(in crate::app) unprotected: Vec<PathBuf>,
    /// Folders that look like backups or copies and hold worlds.
    pub(in crate::app) copies: Vec<PathBuf>,
    /// Links that lead to worlds. What is behind a link isn't backed up.
    pub(in crate::app) linked: Vec<PathBuf>,
    /// The search stopped at `MAX_FOLDERS_READ`, so worlds may be missing.
    pub(in crate::app) gave_up: bool,
}

/// The worlds in subfolders of the server's world folder, the level's own
/// folders aside (`nested_level_folders`).
pub(in crate::app) fn subfolder_worlds(directory: &Path) -> SubfolderWorlds {
    let container = server_world_container(directory, |file| directory.join(file));
    let base = container.unwrap_or_else(|| directory.to_path_buf());
    let outside = !without_dots(&base).starts_with(without_dots(directory));
    let level = level_name(directory, directory);
    let mut search = Search {
        level_folders: nested_level_folders(&level),
        outside,
        ..Search::default()
    };
    // Names that are taken already: the worlds directly here, and the level.
    let mut taken: HashMap<String, usize> = HashMap::new();
    for (entry, is_link) in folders_in(&base) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if is_world_folder(&path, &name) {
            *taken.entry(name.to_lowercase()).or_default() += 1;
        } else if !is_skipped(&name, 1) {
            if is_link {
                search.name_link(&path, Path::new(&name), 1);
            } else {
                search.walk(&path, Path::new(&name), 1, None);
            }
        }
    }
    if let Some(leaf) = Path::new(&level).file_name() {
        *taken
            .entry(leaf.to_string_lossy().to_lowercase())
            .or_default() += 1;
    }

    let mut names: HashMap<String, usize> = HashMap::new();
    for world in &search.worlds {
        *names.entry(leaf_key(world)).or_default() += 1;
    }
    let (mut unprotected, mut live): (Vec<_>, Vec<_>) =
        search.worlds.into_iter().partition(|world| {
            let key = leaf_key(world);
            taken.contains_key(&key) || names[&key] > 1
        });
    if outside {
        unprotected.append(&mut live);
    }
    let mut copies = search.copies;
    let mut linked = search.linked;
    linked.sort();
    live.sort();
    unprotected.sort();
    copies.sort();

    SubfolderWorlds {
        base,
        live,
        unprotected,
        copies,
        linked,
        gave_up: search.gave_up,
    }
}

/// Every folder with a `level.dat` below `folder`, relative to it, however it is
/// named. For a restore, which must not delete a world it doesn't bring back.
pub(in crate::app) fn worlds_below(folder: &Path) -> Vec<PathBuf> {
    fn walk(folder: &Path, relative: &Path, depth: usize, found: &mut Vec<PathBuf>) {
        for (entry, is_link) in folders_in(folder) {
            if is_link {
                continue;
            }
            let relative = relative.join(entry.file_name());
            if entry.path().join("level.dat").is_file() {
                found.push(relative);
            } else if depth < MAX_DEPTH {
                walk(&entry.path(), &relative, depth + 1, found);
            }
        }
    }
    let mut found = vec![];
    walk(folder, Path::new(""), 1, &mut found);
    found.sort();
    found
}

/// The folders directly in `folder`, each with whether it is a link (symlink,
/// junction) to one.
fn folders_in(folder: &Path) -> impl Iterator<Item = (fs::DirEntry, bool)> {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let kind = entry.file_type().ok()?;
            let is_link = kind.is_symlink() && entry.path().is_dir();
            (kind.is_dir() || is_link).then_some((entry, is_link))
        })
}

/// Whether two relative paths name the same folder.
fn is_same_name(first: &Path, second: &Path) -> bool {
    if cfg!(windows) {
        first.to_string_lossy().replace('\\', "/").to_lowercase()
            == second.to_string_lossy().replace('\\', "/").to_lowercase()
    } else {
        first == second
    }
}

fn leaf_key(world: &Path) -> String {
    world
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn is_skipped(name: &str, depth: usize) -> bool {
    // Windows ignores trailing dots and spaces: `config.` is `config`.
    let trimmed = name.trim_end_matches(['.', ' ']);
    name.starts_with('.')
        || (depth == 1
            && OWNED_FOLDERS
                .iter()
                .chain(&SERVER_FOLDERS)
                .any(|skipped| trimmed.eq_ignore_ascii_case(skipped)))
}

/// Whether a folder's name says it keeps backups or copies: `backups`,
/// `world_old`, `arena - Copy`, `2026-01-31_12-00`.
fn looks_like_copy(name: &str) -> bool {
    let name = name.to_lowercase();
    if name.contains("backup") || name.contains("archive") {
        return true;
    }
    let word = name.split(|c: char| !c.is_alphabetic()).any(|word| {
        matches!(
            word,
            "bak"
                | "bkp"
                | "old"
                | "copy"
                | "copies"
                | "trash"
                | "recycle"
                | "snapshot"
                | "snapshots"
        )
    });
    word || holds_date(&name)
}

/// `2026-01-31`, `31.01.2026` or `20260131`, anywhere in the name.
fn holds_date(name: &str) -> bool {
    let numbers = name
        .split(|c: char| !c.is_ascii_digit())
        .filter(|number| !number.is_empty())
        .collect::<Vec<_>>();
    let year = |number: &str| number.len() == 4 && number.starts_with("20");
    let short = |number: &str| number.len() <= 2;
    numbers
        .iter()
        .any(|number| number.len() >= 8 && number.starts_with("20"))
        || numbers.windows(3).any(|part| {
            (year(part[0]) && short(part[1]) && short(part[2]))
                || (short(part[0]) && short(part[1]) && year(part[2]))
        })
}

fn holds_a_server(folder: &Path) -> bool {
    ["server.properties", "mserve.json", "eula.txt"]
        .iter()
        .any(|file| folder.join(file).is_file())
}

#[derive(Default)]
struct Search {
    /// The level's own folders, which are backed up whatever they are named.
    level_folders: Vec<PathBuf>,
    /// The world folder lies outside the server folder.
    outside: bool,
    worlds: Vec<PathBuf>,
    copies: Vec<PathBuf>,
    linked: Vec<PathBuf>,
    folders_read: usize,
    gave_up: bool,
}

impl Search {
    /// Looks for worlds in `folder`, at `depth` below the world folder. `copy`
    /// is the outermost folder above it that looks like an archive.
    fn walk(&mut self, folder: &Path, relative: &Path, depth: usize, copy: Option<&Path>) {
        if self.folders_read >= MAX_FOLDERS_READ {
            self.gave_up = true;
            return;
        }
        // Outside the server folder, a folder with a server in it isn't ours.
        if self.outside && holds_a_server(folder) {
            return;
        }
        self.folders_read += 1;
        let name = relative
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let copy =
            copy.or_else(|| (looks_like_copy(&name) || holds_a_server(folder)).then_some(relative));
        for (entry, is_link) in folders_in(folder) {
            // One world is enough to name an archive.
            if copy.is_some_and(|copy| self.copies.iter().any(|known| known == copy)) {
                return;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_skipped(&name, depth + 1) {
                continue;
            }
            let path = entry.path();
            let relative = relative.join(&name);
            if is_link {
                self.name_link(&path, &relative, depth + 1);
            } else if path.join("level.dat").is_file() {
                if self.is_level_folder(&relative) {
                    continue;
                }
                match copy {
                    Some(copy) => self.copies.push(copy.to_path_buf()),
                    None if looks_like_copy(&name) => self.copies.push(relative),
                    None => self.worlds.push(relative),
                }
            } else if depth + 1 < MAX_DEPTH {
                self.walk(&path, &relative, depth + 1, copy);
            }
        }
    }

    fn is_level_folder(&self, relative: &Path) -> bool {
        self.level_folders
            .iter()
            .any(|level| is_same_name(level, relative))
    }

    /// Records `link` when it leads to a world the backup would miss.
    fn name_link(&mut self, link: &Path, relative: &Path, depth: usize) {
        if !(self.outside && holds_a_server(link)) && self.holds_a_world(link, relative, depth) {
            self.linked.push(relative.to_path_buf());
        }
    }

    /// Whether `folder`, at `depth`, is or holds a world other than the level's
    /// own folders (those are backed up however they are reached).
    fn holds_a_world(&mut self, folder: &Path, relative: &Path, depth: usize) -> bool {
        if folder.join("level.dat").is_file() {
            return !self.is_level_folder(relative);
        }
        if depth >= MAX_DEPTH {
            return false;
        }
        if self.folders_read >= MAX_FOLDERS_READ {
            self.gave_up = true;
            return false;
        }
        self.folders_read += 1;
        folders_in(folder)
            .filter(|(_, is_link)| !is_link)
            .any(|(entry, _)| {
                let name = entry.file_name().to_string_lossy().into_owned();
                !is_skipped(&name, depth + 1)
                    && self.holds_a_world(&entry.path(), &relative.join(&name), depth + 1)
            })
    }
}

#[cfg(test)]
mod tests;
