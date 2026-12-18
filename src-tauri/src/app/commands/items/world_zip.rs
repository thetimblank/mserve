//! Works out which world folders an uploaded zip installs.

use crate::app::support::is_simple_relative_name;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

pub(super) const UNRECOGNIZED_WORLD_ZIP: &str = "This zip does not look like a Minecraft world. Expected a level.dat at the top of the zip, or world folders such as world, world_nether and world_the_end (each with a level.dat, or a DIM-1 or DIM1 folder), optionally inside one folder.";

/// The folders and files of a zip, as relative paths, read from its entry
/// names without extracting anything.
struct ZipTree {
    folders: BTreeSet<PathBuf>,
    files: BTreeSet<PathBuf>,
}

impl ZipTree {
    fn read(zip_path: &Path) -> Result<Self, String> {
        let zip_file = fs::File::open(zip_path).map_err(|err| err.to_string())?;
        let mut archive = zip::ZipArchive::new(zip_file).map_err(|err| err.to_string())?;
        let mut tree = ZipTree {
            folders: BTreeSet::new(),
            files: BTreeSet::new(),
        };
        for index in 0..archive.len() {
            let file = archive.by_index(index).map_err(|err| err.to_string())?;
            let path = file
                .enclosed_name()
                .ok_or_else(|| "Invalid zip entry path.".to_string())?;
            for ancestor in path.ancestors().skip(1) {
                if !ancestor.as_os_str().is_empty() {
                    tree.folders.insert(ancestor.to_path_buf());
                }
            }
            if file.name().ends_with('/') {
                tree.folders.insert(path);
            } else {
                tree.files.insert(path);
            }
        }
        Ok(tree)
    }

    /// A world folder: it has a `level.dat`, or (for a world or a Bukkit-style
    /// dimension folder without one) a Nether or End dimension folder.
    fn is_world_folder(&self, folder: &Path) -> bool {
        self.files.contains(&folder.join("level.dat"))
            || self.folders.contains(&folder.join("DIM-1"))
            || self.folders.contains(&folder.join("DIM1"))
    }

    /// The sub-folders of `folder`, sorted, without macOS `__MACOSX` metadata.
    fn child_folders(&self, folder: &Path) -> Vec<PathBuf> {
        self.folders
            .iter()
            .filter(|path| path.parent() == Some(folder) && !path.ends_with("__MACOSX"))
            .cloned()
            .collect()
    }
}

/// Works out which folders of a world zip to install, and under which name at
/// the server root:
/// - `level.dat` at the top: the whole zip is one world, named after the zip;
/// - one folder holding `level.dat` (`MyMap/level.dat`, the usual download
///   layout): that folder, named after the zip;
/// - several world folders side by side (Bukkit's `world`, `world_nether`,
///   `world_the_end`): each one under its own name, since the dimension
///   folders are found by name.
///
/// A single wrapper folder around any of these is looked through. Loose files,
/// `__MACOSX` and folders that are not worlds are ignored; a zip with no world
/// at all is refused.
pub(super) fn world_zip_plan(
    zip_path: &Path,
    zip_name: &str,
) -> Result<Vec<(PathBuf, String)>, String> {
    let tree = ZipTree::read(zip_path)?;
    let mut root = PathBuf::new();
    let mut folders = tree.child_folders(&root);
    if !tree.is_world_folder(&root) && folders.len() == 1 && !tree.is_world_folder(&folders[0]) {
        root = folders.remove(0);
        folders = tree.child_folders(&root);
    }
    if tree.is_world_folder(&root) {
        return Ok(vec![(root, zip_name.to_string())]);
    }

    // Extras shipped next to a map (a resource pack, screenshots) are not
    // worlds and are left out, like loose files.
    folders.retain(|folder| tree.is_world_folder(folder));
    if folders.is_empty() {
        return Err(UNRECOGNIZED_WORLD_ZIP.to_string());
    }
    if let [folder] = folders.as_slice()
        && tree.files.contains(&folder.join("level.dat"))
    {
        return Ok(vec![(folder.clone(), zip_name.to_string())]);
    }

    folders
        .into_iter()
        .map(|folder| {
            let name = folder
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| is_simple_relative_name(name))
                .ok_or_else(|| "Invalid item name.".to_string())?
                .to_string();
            Ok((folder, name))
        })
        .collect()
}
