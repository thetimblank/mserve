//! Swaps staged items into place, with the replaced ones going to the trash and back if it fails.

use super::{file_name_lossy, quoted_list, remove_path};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};

/// Sends items to the system trash and gets them back, so a replace that
/// fails half way can be undone (a fake stands in for it in tests).
pub(super) trait Recycler {
    fn delete(&self, path: &Path) -> Result<(), String>;
    /// Puts the item most recently trashed from `original` back there.
    fn restore(&self, original: &Path) -> Result<(), String>;
}

/// The system trash. Each `delete` notes the trash entry it created, so
/// `restore` puts back exactly that item and never an older one of the same
/// name.
#[derive(Default)]
pub(super) struct SystemTrash {
    entries: RefCell<HashMap<PathBuf, OsString>>,
}

impl Recycler for SystemTrash {
    fn delete(&self, path: &Path) -> Result<(), String> {
        let before = trash_entries_from(path);
        trash::delete(path).map_err(|err| err.to_string())?;
        if let Some(id) = trash_entries_from(path)
            .into_iter()
            .find(|id| !before.contains(id))
        {
            self.entries.borrow_mut().insert(path.to_path_buf(), id);
        }
        Ok(())
    }

    fn restore(&self, original: &Path) -> Result<(), String> {
        let id = self
            .entries
            .borrow_mut()
            .remove(original)
            .ok_or("No trash entry was recorded for it.")?;
        restore_trash_entry(&id)
    }
}

/// The ids of the trash entries that came from `path`.
#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
fn trash_entries_from(path: &Path) -> Vec<OsString> {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return vec![];
    };
    let Ok(parent) = dunce::canonicalize(parent) else {
        return vec![];
    };
    trash::os_limited::list()
        .unwrap_or_default()
        .into_iter()
        .filter(|item| item.name.as_os_str() == name && same_folder(&item.original_parent, &parent))
        .map(|item| item.id)
        .collect()
}

#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
fn restore_trash_entry(id: &OsStr) -> Result<(), String> {
    let item = trash::os_limited::list()
        .map_err(|err| err.to_string())?
        .into_iter()
        .find(|item| item.id.as_os_str() == id)
        .ok_or("It is no longer in the trash.")?;
    trash::os_limited::restore_all([item]).map_err(|err| err.to_string())
}

/// Whether the trash's record of a parent folder is `folder` (canonical).
/// Windows paths compare case-insensitively.
#[cfg(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
))]
fn same_folder(recorded: &Path, folder: &Path) -> bool {
    let recorded = dunce::canonicalize(recorded).unwrap_or_else(|_| recorded.to_path_buf());
    if cfg!(windows) {
        recorded.to_string_lossy().to_lowercase() == folder.to_string_lossy().to_lowercase()
    } else {
        recorded == folder
    }
}

// The trash can't be listed or restored from here (macOS).
#[cfg(not(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
)))]
fn trash_entries_from(_path: &Path) -> Vec<OsString> {
    vec![]
}

#[cfg(not(any(
    target_os = "windows",
    all(
        unix,
        not(target_os = "macos"),
        not(target_os = "ios"),
        not(target_os = "android")
    )
)))]
fn restore_trash_entry(_id: &OsStr) -> Result<(), String> {
    Err("Restoring from the trash is not supported here.".to_string())
}

#[cfg(windows)]
const TRASH_NAME: &str = "Recycle Bin";
#[cfg(not(windows))]
const TRASH_NAME: &str = "Trash";

/// One destination `install_staged` has worked on: whether its old item went
/// to the trash, and whether the new item reached it.
struct Swap {
    destination: PathBuf,
    trashed: bool,
    in_place: bool,
}

/// Moves each staged item into `target_root` under its name, all or nothing.
/// An existing item goes to the trash from where it is (so restoring it from
/// the trash puts it back in place), and the new item is moved in right after.
/// If either step fails, every item handled so far is undone: the new item is
/// removed (its upload source is untouched) and the old one restored from the
/// trash. Returns the installed names.
pub(super) fn install_staged(
    target_root: &Path,
    items: &[(PathBuf, String)],
    recycler: &impl Recycler,
) -> Result<Vec<String>, String> {
    let mut swaps: Vec<Swap> = vec![];
    for (staged, name) in items {
        let destination = target_root.join(name);
        let trashed = destination.exists();
        if trashed && let Err(err) = recycler.delete(&destination) {
            let message = format!("Could not replace the existing \"{name}\": {err}");
            return Err(undo_swaps(&swaps, recycler, message));
        }
        let moved = fs::rename(staged, &destination);
        swaps.push(Swap {
            destination,
            trashed,
            in_place: moved.is_ok(),
        });
        if let Err(err) = moved {
            let message = format!("Could not install \"{name}\": {err}");
            return Err(undo_swaps(&swaps, recycler, message));
        }
    }
    Ok(items.iter().map(|(_, name)| name.clone()).collect())
}

/// Undoes `install_staged`, newest first. Returns `message`, plus where to find
/// any old item that could not be restored from the trash.
fn undo_swaps(swaps: &[Swap], recycler: &impl Recycler, message: String) -> String {
    let mut in_trash = vec![];
    for swap in swaps.iter().rev() {
        if swap.in_place {
            remove_path(&swap.destination);
        }
        if swap.trashed && recycler.restore(&swap.destination).is_err() {
            in_trash.push(file_name_lossy(&swap.destination));
        }
    }
    if in_trash.is_empty() {
        return message;
    }
    let pronoun = if in_trash.len() == 1 { "it" } else { "them" };
    format!(
        "{message}. The previous {} could not be put back: look for {pronoun} in the {TRASH_NAME}.",
        quoted_list(&in_trash)
    )
}

#[cfg(test)]
mod tests {
    use super::super::test_support::read;
    use super::super::upload_tests::entry_names;
    use super::*;

    /// A trash in a temp folder: `delete` moves an item in and remembers where
    /// it came from; `restore` moves the newest one from that place back, or
    /// fails when `can_restore` is false (as on macOS).
    struct FakeTrash {
        bin: tempfile::TempDir,
        can_restore: bool,
        trashed: std::cell::RefCell<Vec<(PathBuf, PathBuf)>>,
    }

    impl FakeTrash {
        fn new(can_restore: bool) -> Self {
            FakeTrash {
                bin: tempfile::tempdir().unwrap(),
                can_restore,
                trashed: Default::default(),
            }
        }

        fn originals(&self) -> Vec<PathBuf> {
            self.trashed
                .borrow()
                .iter()
                .map(|(original, _)| original.clone())
                .collect()
        }
    }

    impl Recycler for FakeTrash {
        fn delete(&self, path: &Path) -> Result<(), String> {
            let mut trashed = self.trashed.borrow_mut();
            let slot = self.bin.path().join(trashed.len().to_string());
            fs::rename(path, &slot).map_err(|err| err.to_string())?;
            trashed.push((path.to_path_buf(), slot));
            Ok(())
        }

        fn restore(&self, original: &Path) -> Result<(), String> {
            if !self.can_restore {
                return Err("unsupported".to_string());
            }
            let mut trashed = self.trashed.borrow_mut();
            let index = trashed
                .iter()
                .rposition(|(path, _)| path == original)
                .ok_or("not trashed")?;
            let (_, slot) = trashed.remove(index);
            fs::rename(slot, original).map_err(|err| err.to_string())
        }
    }

    /// A target root holding an old `world`, plus a staged new one.
    fn root_with_old_world() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("world")).unwrap();
        fs::write(root.path().join("world").join("level.dat"), "old").unwrap();
        fs::create_dir_all(root.path().join("staged")).unwrap();
        fs::write(root.path().join("staged").join("level.dat"), "new").unwrap();
        root
    }

    #[test]
    fn replacing_trashes_the_old_item_from_its_original_path() {
        let root = root_with_old_world();
        let root = root.path();
        let trash = FakeTrash::new(true);
        let items = [(root.join("staged"), "world".to_string())];
        assert_eq!(install_staged(root, &items, &trash).unwrap(), vec!["world"]);
        assert_eq!(read(&root.join("world").join("level.dat")), "new");
        // Restoring from the trash would put it back where it was.
        assert_eq!(trash.originals(), vec![root.join("world")]);
        assert_eq!(entry_names(root), vec!["world"]);
    }

    #[test]
    fn a_failed_install_restores_every_replaced_item_from_the_trash() {
        let root = root_with_old_world();
        let root = root.path();
        let trash = FakeTrash::new(true);
        let items = [
            (root.join("staged"), "world".to_string()),
            (root.join("missing"), "world_nether".to_string()),
        ];
        let err = install_staged(root, &items, &trash).unwrap_err();
        assert!(err.starts_with("Could not install \"world_nether\""));
        assert!(!err.contains(TRASH_NAME));
        assert_eq!(read(&root.join("world").join("level.dat")), "old");
        assert_eq!(entry_names(root), vec!["world"]);
        assert!(trash.originals().is_empty());
    }

    #[test]
    fn a_failed_install_says_where_an_unrestorable_old_item_is() {
        let root = root_with_old_world();
        let root = root.path();
        let trash = FakeTrash::new(false);
        let items = [
            (root.join("staged"), "world".to_string()),
            (root.join("missing"), "world_nether".to_string()),
        ];
        let err = install_staged(root, &items, &trash).unwrap_err();
        assert!(err.ends_with(&format!(
            ". The previous \"world\" could not be put back: look for it in the {TRASH_NAME}."
        )));
        assert!(!err.contains('\u{2014}'));
        // The new world is taken back out and the old one is kept in the trash.
        assert!(entry_names(root).is_empty());
        assert_eq!(trash.originals(), vec![root.join("world")]);
    }
}
