use super::super::support::{
    add_path_to_zip, copy_dir_filtered, extract_zip_to_directory, forget_content_meta, home_dir,
    is_simple_relative_name, item_roots, list_backups, list_datapacks, list_mods, list_plugins,
    list_worlds, path_size_bytes, remove_item_to_trash, resolve_item_locations,
    toggle_item_activation,
};
use super::super::{
    DiskSpaceInfo, ExportWorldResult, ItemActionPayload, ServerScanResult, ServerStorageInfo,
    ToggleItemPayload, UploadItemPayload, UploadPreview,
};
use super::run_blocking;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use walkdir::WalkDir;
use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

#[tauri::command]
pub(in crate::app) async fn delete_server_item(payload: ItemActionPayload) -> Result<(), String> {
    run_blocking(move || remove_item_to_trash(&payload)).await
}

#[tauri::command]
pub(in crate::app) async fn uninstall_server_item(
    payload: ItemActionPayload,
) -> Result<(), String> {
    if payload.item_type != "plugin" && payload.item_type != "mod" {
        return Err("Uninstall is only supported for plugins and mods.".to_string());
    }

    run_blocking(move || remove_item_to_trash(&payload)).await
}

#[tauri::command]
pub(in crate::app) async fn export_server_world(
    payload: ItemActionPayload,
) -> Result<ExportWorldResult, String> {
    run_blocking(move || export_server_world_blocking(&payload)).await
}

fn export_server_world_blocking(payload: &ItemActionPayload) -> Result<ExportWorldResult, String> {
    if payload.item_type != "world" {
        return Err("Export is only supported for worlds.".to_string());
    }

    let directory = PathBuf::from(payload.directory.trim());
    if !directory.exists() || !directory.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }

    let file = payload.file.trim();
    if !is_simple_relative_name(file) {
        return Err("Invalid world path.".to_string());
    }

    let (active_path, inactive_path) = resolve_item_locations(&directory, "world", file)?;
    let world_path = if active_path.exists() {
        active_path
    } else if inactive_path.exists() {
        inactive_path
    } else {
        return Err("World folder not found.".to_string());
    };

    if !world_path.is_dir() {
        return Err("World export expects a directory.".to_string());
    }

    let downloads = home_dir().join("Downloads");
    fs::create_dir_all(&downloads).map_err(|err| err.to_string())?;

    let timestamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let zip_path = downloads.join(format!("{file}-{timestamp}.zip"));
    if let Err(err) = write_world_zip(&world_path, &zip_path) {
        let _ = fs::remove_file(&zip_path);
        return Err(err);
    }

    Ok(ExportWorldResult {
        path: zip_path.to_string_lossy().to_string(),
    })
}

/// Zips `world_path` into `zip_path`. `session.lock` is skipped: it only marks
/// the world as open, and a running server holds an OS lock on it.
fn write_world_zip(world_path: &Path, zip_path: &Path) -> Result<(), String> {
    let zip_file = fs::File::create(zip_path).map_err(|err| err.to_string())?;
    let mut zip = zip::ZipWriter::new(zip_file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    for entry in WalkDir::new(world_path) {
        let entry = entry.map_err(|err| err.to_string())?;
        if entry.file_name() == "session.lock" {
            continue;
        }
        add_path_to_zip(&mut zip, world_path, entry.path(), options)?;
    }

    zip.finish().map_err(|err| err.to_string())?;
    Ok(())
}

#[tauri::command]
pub(in crate::app) async fn preview_server_item_upload(
    payload: UploadItemPayload,
) -> Result<UploadPreview, String> {
    run_blocking(move || preview_server_item_upload_blocking(&payload)).await
}

#[tauri::command]
pub(in crate::app) async fn upload_server_item(payload: UploadItemPayload) -> Result<(), String> {
    run_blocking(move || upload_server_item_blocking(&payload)).await
}

/// A validated upload request: where it goes and under which name.
struct UploadTarget {
    server_directory: PathBuf,
    source_path: PathBuf,
    target_root: PathBuf,
    /// The source's name, without `.zip` for a world zip.
    target_name: String,
    is_world_zip: bool,
}

fn resolve_upload(payload: &UploadItemPayload) -> Result<UploadTarget, String> {
    let server_directory = PathBuf::from(payload.directory.trim());
    if !server_directory.exists() || !server_directory.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }

    let source_path = PathBuf::from(payload.source_path.trim());
    if !source_path.exists() {
        return Err("Source item does not exist.".to_string());
    }

    let item_type = payload.item_type.as_str();
    let (target_root, _) = item_roots(&server_directory, item_type)?;

    let source_name = source_path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "Invalid source file name.".to_string())?;

    let is_world_zip =
        item_type == "world" && !source_path.is_dir() && has_zip_extension(source_name);
    let target_name = if is_world_zip {
        &source_name[..source_name.len() - ".zip".len()]
    } else {
        source_name
    };
    if !is_simple_relative_name(target_name) {
        return Err("Invalid item name.".to_string());
    }
    let target_name = target_name.to_string();

    Ok(UploadTarget {
        server_directory,
        source_path,
        target_root,
        target_name,
        is_world_zip,
    })
}

/// What `upload` installs: each pair is a path inside the staged upload (empty
/// for the whole of it) and the name it gets at the target root.
fn upload_plan(upload: &UploadTarget) -> Result<Vec<(PathBuf, String)>, String> {
    if upload.is_world_zip {
        world_zip_plan(&upload.source_path, &upload.target_name)
    } else {
        Ok(vec![(PathBuf::new(), upload.target_name.clone())])
    }
}

/// Lists what an upload would install and replace, without changing anything,
/// so the UI can ask before an existing world is replaced.
fn preview_server_item_upload_blocking(
    payload: &UploadItemPayload,
) -> Result<UploadPreview, String> {
    let upload = resolve_upload(payload)?;
    let names: Vec<String> = upload_plan(&upload)?
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    let replaces = names
        .iter()
        .filter(|name| upload.target_root.join(name).exists())
        .cloned()
        .collect();
    Ok(UploadPreview { names, replaces })
}

fn upload_server_item_blocking(payload: &UploadItemPayload) -> Result<(), String> {
    let upload = resolve_upload(payload)?;
    let plan = upload_plan(&upload)?;
    let target_root = &upload.target_root;
    fs::create_dir_all(target_root).map_err(|err| err.to_string())?;

    // Build the new item next to its destination first, so a failed copy or
    // extraction never costs the existing item.
    let staging = target_root.join(format!(".{}.mserve-upload", upload.target_name));
    let _claim = StagingClaim::claim(&staging)?;
    clean_upload_leftovers(target_root);
    remove_path(&staging);
    let staged = if upload.source_path.is_dir() {
        copy_dir_filtered(&upload.source_path, &staging)
    } else if upload.is_world_zip {
        extract_zip_to_directory(&upload.source_path, &staging)
    } else {
        fs::copy(&upload.source_path, &staging)
            .map(|_| ())
            .map_err(|err| err.to_string())
    };
    if let Err(err) = staged {
        remove_path(&staging);
        return Err(err);
    }

    let items: Vec<(PathBuf, String)> = plan
        .into_iter()
        .map(|(inner, name)| {
            let staged = if inner.as_os_str().is_empty() {
                staging.clone()
            } else {
                staging.join(inner)
            };
            (staged, name)
        })
        .collect();
    let installed = install_staged(target_root, &items, &SystemTrash::default());
    // Whatever was not installed: a wrapper folder, `__MACOSX`, loose files.
    remove_path(&staging);
    installed?;

    // Any catalog provenance recorded for the old files no longer applies.
    for (_, name) in &items {
        forget_content_meta(&upload.server_directory, &payload.item_type, name);
    }
    Ok(())
}

/// Staging folders of uploads still running, which cleanup must not touch.
static ACTIVE_STAGING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// Marks a staging folder as in use by this upload until dropped.
struct StagingClaim(PathBuf);

impl StagingClaim {
    fn claim(staging: &Path) -> Result<Self, String> {
        let mut active = ACTIVE_STAGING.lock().unwrap_or_else(|err| err.into_inner());
        if !active.insert(staging.to_path_buf()) {
            return Err("This item is already being uploaded.".to_string());
        }
        Ok(StagingClaim(staging.to_path_buf()))
    }
}

impl Drop for StagingClaim {
    fn drop(&mut self) {
        let mut active = ACTIVE_STAGING.lock().unwrap_or_else(|err| err.into_inner());
        active.remove(&self.0);
    }
}

/// Best-effort cleanup of what an interrupted upload can leave in
/// `target_root`: a `.<name>.mserve-upload` staging folder no running upload
/// owns, or a `.mserve-replaced` holding folder from an earlier build of this
/// code, which may hold an old world and so goes to the trash instead.
fn clean_upload_leftovers(target_root: &Path) {
    let Ok(entries) = fs::read_dir(target_root) else {
        return;
    };
    // Held throughout, so no upload can claim a folder while it is removed.
    let active = ACTIVE_STAGING.lock().unwrap_or_else(|err| err.into_inner());
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with('.') || active.contains(&entry.path()) {
            continue;
        }
        if name.ends_with(".mserve-upload") {
            remove_path(&entry.path());
        } else if name.starts_with(".mserve-replaced") || name.ends_with(".mserve-replaced") {
            let _ = trash::delete(entry.path());
        }
    }
}

const UNRECOGNIZED_WORLD_ZIP: &str = "This zip does not look like a Minecraft world. Expected a level.dat at the top of the zip, or world folders such as world, world_nether and world_the_end (each with a level.dat, or a DIM-1 or DIM1 folder), optionally inside one folder.";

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
fn world_zip_plan(zip_path: &Path, zip_name: &str) -> Result<Vec<(PathBuf, String)>, String> {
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

/// Sends items to the system trash and gets them back, so a replace that
/// fails half way can be undone (a fake stands in for it in tests).
trait Recycler {
    fn delete(&self, path: &Path) -> Result<(), String>;
    /// Puts the item most recently trashed from `original` back there.
    fn restore(&self, original: &Path) -> Result<(), String>;
}

/// The system trash. Each `delete` notes the trash entry it created, so
/// `restore` puts back exactly that item and never an older one of the same
/// name.
#[derive(Default)]
struct SystemTrash {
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
fn install_staged(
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

fn file_name_lossy(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn quoted_list(names: &[String]) -> String {
    names
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(", ")
}

fn has_zip_extension(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
}

/// Best-effort removal of a staged file or directory.
fn remove_path(path: &Path) {
    if path.is_dir() {
        let _ = fs::remove_dir_all(path);
    } else {
        let _ = fs::remove_file(path);
    }
}

#[tauri::command]
pub(in crate::app) async fn scan_server_contents(
    directory: String,
) -> Result<ServerScanResult, String> {
    run_blocking(move || {
        let directory_path = PathBuf::from(directory.trim());
        if !directory_path.exists() || !directory_path.is_dir() {
            return Err("Server directory does not exist.".to_string());
        }

        let explicit = false;
        let worlds = list_worlds(&directory_path);
        let backups = list_backups(&directory_path);
        let worlds_size_bytes = worlds
            .iter()
            .filter(|world| world.activated)
            .fold(0_u64, |total, world| {
                total.saturating_add(world.size.unwrap_or(0))
            });
        let backups_size_bytes = backups
            .iter()
            .fold(0_u64, |total, backup| total.saturating_add(backup.size));

        Ok(ServerScanResult {
            plugins: list_plugins(&directory_path, explicit),
            mods: list_mods(&directory_path, explicit),
            worlds,
            datapacks: list_datapacks(&directory_path, explicit),
            backups,
            worlds_size_bytes,
            backups_size_bytes,
        })
    })
    .await
}

#[tauri::command]
pub(in crate::app) fn set_server_item_active(payload: ToggleItemPayload) -> Result<(), String> {
    toggle_item_activation(payload)
}

/// Batched disk-usage rollup for the dashboard: total directory size plus the
/// worlds and backups split, for every server directory in one call. Missing
/// directories report zeros rather than failing the whole batch.
#[tauri::command]
pub(in crate::app) async fn get_servers_storage(
    directories: Vec<String>,
) -> Result<Vec<ServerStorageInfo>, String> {
    run_blocking(move || Ok(directories.into_iter().map(server_storage).collect())).await
}

fn server_storage(directory: String) -> ServerStorageInfo {
    let directory_path = PathBuf::from(directory.trim());
    if !directory_path.is_dir() {
        return ServerStorageInfo {
            directory,
            total_bytes: 0,
            worlds_bytes: 0,
            backups_bytes: 0,
        };
    }

    let total_bytes = path_size_bytes(&directory_path);
    let worlds_bytes = list_worlds(&directory_path)
        .iter()
        .filter(|world| world.activated)
        .fold(0_u64, |total, world| {
            total.saturating_add(world.size.unwrap_or(0))
        });
    let backups_bytes = list_backups(&directory_path)
        .iter()
        .fold(0_u64, |total, backup| total.saturating_add(backup.size));

    ServerStorageInfo {
        directory,
        total_bytes,
        worlds_bytes,
        backups_bytes,
    }
}

/// Size and free space of the disk that holds `path`, for the backup storage
/// limit recommendation. The path may not exist yet (the wizard asks before the
/// server folder is created), so the nearest existing ancestor is measured.
#[tauri::command]
pub(in crate::app) async fn get_disk_space(path: String) -> Result<DiskSpaceInfo, String> {
    run_blocking(move || disk_space_for_path(&path)).await
}

fn disk_space_for_path(path: &str) -> Result<DiskSpaceInfo, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("No folder was given to check disk space for.".to_string());
    }

    let existing = Path::new(trimmed)
        .ancestors()
        .find(|candidate| !candidate.as_os_str().is_empty() && candidate.exists())
        .ok_or_else(|| format!("Could not find the drive for {trimmed}."))?;
    let canonical = dunce::canonicalize(existing).map_err(|err| err.to_string())?;

    let disks = sysinfo::Disks::new_with_refreshed_list();
    let candidates: Vec<(PathBuf, u64, u64)> = disks
        .list()
        .iter()
        .map(|disk| {
            (
                disk.mount_point().to_path_buf(),
                disk.total_space(),
                disk.available_space(),
            )
        })
        .collect();

    let index = pick_disk_for_path(&canonical, &candidates, cfg!(windows))
        .ok_or_else(|| format!("Could not find the drive for {trimmed}."))?;
    let (mount_point, total_bytes, available_bytes) = &candidates[index];
    Ok(DiskSpaceInfo {
        total_bytes: *total_bytes,
        available_bytes: *available_bytes,
        mount_point: mount_point.to_string_lossy().into_owned(),
    })
}

/// Index of the disk whose mount point is the longest (component-wise) prefix
/// of `path`. Windows paths compare case-insensitively.
fn pick_disk_for_path(
    path: &Path,
    disks: &[(PathBuf, u64, u64)],
    case_insensitive: bool,
) -> Option<usize> {
    let normalize = |value: &Path| -> PathBuf {
        if case_insensitive {
            PathBuf::from(value.to_string_lossy().to_lowercase())
        } else {
            value.to_path_buf()
        }
    };
    let target = normalize(path);
    disks
        .iter()
        .enumerate()
        .filter(|(_, (mount, _, _))| target.starts_with(normalize(mount)))
        .max_by_key(|(_, (mount, _, _))| mount.components().count())
        .map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::super::super::support::testkit::write_server;
    use super::*;

    fn disk(mount: &str) -> (PathBuf, u64, u64) {
        (PathBuf::from(mount), 100, 50)
    }

    #[test]
    fn picks_the_longest_matching_mount_point() {
        let disks = [disk("/"), disk("/home"), disk("/home/user/games")];
        let path = Path::new("/home/user/games/survival");
        assert_eq!(pick_disk_for_path(path, &disks, false), Some(2));
        assert_eq!(
            pick_disk_for_path(Path::new("/home/other"), &disks, false),
            Some(1)
        );
        assert_eq!(
            pick_disk_for_path(Path::new("/srv/mc"), &disks, false),
            Some(0)
        );
    }

    #[test]
    fn matches_whole_components_only() {
        let disks = [disk("/"), disk("/home")];
        assert_eq!(
            pick_disk_for_path(Path::new("/homestead/mc"), &disks, false),
            Some(0)
        );
    }

    #[test]
    fn returns_none_without_a_matching_disk() {
        let disks = [disk("/mnt/data")];
        assert_eq!(
            pick_disk_for_path(Path::new("/srv/mc"), &disks, false),
            None
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_drive_letters_compare_case_insensitively() {
        let disks = [disk(r"C:\"), disk(r"D:\")];
        assert_eq!(
            pick_disk_for_path(Path::new(r"d:\Servers\Survival"), &disks, true),
            Some(1)
        );
        assert_eq!(
            pick_disk_for_path(Path::new(r"C:\Users\me"), &disks, true),
            Some(0)
        );
    }

    #[test]
    fn measures_the_nearest_existing_ancestor() {
        let missing = std::env::temp_dir()
            .join("mserve-disk-space-test-missing")
            .join("server");
        let info = disk_space_for_path(&missing.to_string_lossy()).expect("disk for temp dir");
        assert!(info.total_bytes > 0);
        assert!(!info.mount_point.is_empty());
    }

    #[test]
    fn rejects_an_empty_path() {
        assert!(disk_space_for_path("   ").is_err());
    }

    fn write_zip(path: &Path, entries: &[(&str, &str)]) {
        use std::io::Write;
        let mut writer = zip::ZipWriter::new(fs::File::create(path).unwrap());
        for (name, contents) in entries {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            writer.write_all(contents.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
    }

    /// Uploads `entries`, zipped as `zip_name`, as a world into a fresh server
    /// directory and returns that directory.
    fn upload_world_zip(zip_name: &str, entries: &[(&str, &str)]) -> tempfile::TempDir {
        let server = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let archive = source.path().join(zip_name);
        write_zip(&archive, entries);
        upload_server_item_blocking(&UploadItemPayload {
            directory: server.path().to_string_lossy().to_string(),
            item_type: "world".to_string(),
            source_path: archive.to_string_lossy().to_string(),
        })
        .unwrap();
        server
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    fn entry_names(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_world_is_uploaded_into_the_world_container() {
        // BUG-047
        let server = tempfile::tempdir().unwrap();
        write_server(server.path(), "paper", "1.21.4", &["--universe", "worlds"]);
        let source = tempfile::tempdir().unwrap();
        let archive = source.path().join("survival.zip");
        write_zip(&archive, &[("level.dat", "nbt")]);

        upload_server_item_blocking(&UploadItemPayload {
            directory: server.path().to_string_lossy().to_string(),
            item_type: "world".to_string(),
            source_path: archive.to_string_lossy().to_string(),
        })
        .unwrap();

        assert_eq!(entry_names(server.path()), vec!["mserve.json", "worlds"]);
        let worlds = server.path().join("worlds");
        assert_eq!(entry_names(&worlds), vec!["survival"]);
        assert_eq!(read(&worlds.join("survival").join("level.dat")), "nbt");
    }

    #[test]
    fn world_zip_with_one_top_level_world_folder_is_flattened() {
        // BUG-017: a downloaded map is usually zipped as `MyMap/level.dat`.
        let server = upload_world_zip(
            "world.zip",
            &[
                ("world/level.dat", "nbt"),
                ("world/region/r.0.0.mca", "region"),
            ],
        );
        let world = server.path().join("world");
        assert_eq!(read(&world.join("level.dat")), "nbt");
        assert_eq!(read(&world.join("region").join("r.0.0.mca")), "region");
        assert!(!world.join("world").exists());
        // No staging folder is left behind.
        assert_eq!(entry_names(server.path()), vec!["world"]);
        assert_eq!(list_worlds(server.path()).len(), 1);
    }

    #[test]
    fn flattened_world_takes_the_zip_name_and_ignores_macos_metadata_and_loose_files() {
        let server = upload_world_zip(
            "Skyblock Map.zip",
            &[
                ("Skyblock/level.dat", "nbt"),
                ("__MACOSX/Skyblock/._level.dat", "meta"),
                ("README.txt", "credits"),
            ],
        );
        let world = server.path().join("Skyblock Map");
        assert_eq!(read(&world.join("level.dat")), "nbt");
        assert_eq!(entry_names(&world), vec!["level.dat"]);
        assert_eq!(entry_names(server.path()), vec!["Skyblock Map"]);
    }

    #[test]
    fn world_zip_with_level_dat_at_its_root_is_extracted_as_is() {
        let server = upload_world_zip(
            "survival.zip",
            &[("level.dat", "nbt"), ("region/r.0.0.mca", "region")],
        );
        let world = server.path().join("survival");
        assert_eq!(read(&world.join("level.dat")), "nbt");
        assert_eq!(entry_names(&world), vec!["level.dat", "region"]);
    }

    const SPLIT_WORLD: &[(&str, &str)] = &[
        ("world/level.dat", "overworld"),
        ("world/region/r.0.0.mca", "region"),
        ("world_nether/level.dat", "nether"),
        ("world_nether/DIM-1/region/r.0.0.mca", "nether region"),
        // A dimension folder without its own level.dat is still recognized.
        ("world_the_end/DIM1/region/r.0.0.mca", "end region"),
    ];

    #[test]
    fn split_world_zip_installs_each_dimension_folder_at_the_server_root() {
        let server = upload_world_zip("survival.zip", SPLIT_WORLD);
        assert_eq!(
            entry_names(server.path()),
            vec!["world", "world_nether", "world_the_end"]
        );
        let root = server.path();
        assert_eq!(read(&root.join("world").join("level.dat")), "overworld");
        assert_eq!(
            read(&root.join("world_nether").join("DIM-1/region/r.0.0.mca")),
            "nether region"
        );
        assert_eq!(
            read(&root.join("world_the_end").join("DIM1/region/r.0.0.mca")),
            "end region"
        );
        assert_eq!(list_worlds(root).len(), 3);
    }

    #[test]
    fn split_world_zip_inside_one_wrapper_folder_is_installed_the_same_way() {
        let mut entries: Vec<(String, &str)> = SPLIT_WORLD
            .iter()
            .map(|(name, contents)| (format!("MyMap/{name}"), *contents))
            .collect();
        entries.push(("README.txt".to_string(), "credits"));
        entries.push(("__MACOSX/MyMap/._world".to_string(), "meta"));
        let entries: Vec<(&str, &str)> = entries
            .iter()
            .map(|(name, contents)| (name.as_str(), *contents))
            .collect();

        let server = upload_world_zip("MyMap.zip", &entries);
        assert_eq!(
            entry_names(server.path()),
            vec!["world", "world_nether", "world_the_end"]
        );
        assert_eq!(
            read(&server.path().join("world").join("level.dat")),
            "overworld"
        );
    }

    /// Uploads a world zip expected to be refused; returns the error and
    /// checks the server directory was left empty.
    fn refused_world_zip(entries: &[(&str, &str)]) -> String {
        let server = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let archive = source.path().join("maps.zip");
        write_zip(&archive, entries);
        let err = upload_server_item_blocking(&UploadItemPayload {
            directory: server.path().to_string_lossy().to_string(),
            item_type: "world".to_string(),
            source_path: archive.to_string_lossy().to_string(),
        })
        .unwrap_err();
        assert!(entry_names(server.path()).is_empty());
        err
    }

    #[test]
    fn world_zip_with_no_recognizable_world_is_refused() {
        let err = refused_world_zip(&[("notes/readme.txt", "hi")]);
        assert_eq!(err, UNRECOGNIZED_WORLD_ZIP);
        assert!(!err.contains('\u{2014}'));

        let err = refused_world_zip(&[("region/r.0.0.mca", "region")]);
        assert_eq!(err, UNRECOGNIZED_WORLD_ZIP);
    }

    #[test]
    fn world_zip_leaves_out_folders_that_are_not_worlds() {
        let server = upload_world_zip(
            "Castle.zip",
            &[
                ("Castle/level.dat", "nbt"),
                ("Castle Resource Pack/pack.mcmeta", "{}"),
            ],
        );
        assert_eq!(entry_names(server.path()), vec!["Castle"]);
        assert_eq!(read(&server.path().join("Castle").join("level.dat")), "nbt");

        let server = upload_world_zip(
            "survival.zip",
            &[
                ("world/level.dat", "nbt"),
                ("world_nether/DIM-1/region/r.0.0.mca", "region"),
                ("screenshots/a.png", "png"),
            ],
        );
        assert_eq!(entry_names(server.path()), vec!["world", "world_nether"]);
    }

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

    fn preview(server: &Path, item_type: &str, source: &Path) -> Result<UploadPreview, String> {
        preview_server_item_upload_blocking(&UploadItemPayload {
            directory: server.to_string_lossy().to_string(),
            item_type: item_type.to_string(),
            source_path: source.to_string_lossy().to_string(),
        })
    }

    #[test]
    fn preview_lists_the_worlds_a_split_zip_installs_and_the_ones_it_replaces() {
        let server = tempfile::tempdir().unwrap();
        fs::create_dir_all(server.path().join("world")).unwrap();
        fs::write(server.path().join("world").join("level.dat"), "live").unwrap();
        let source = tempfile::tempdir().unwrap();
        let archive = source.path().join("CoolMap.zip");
        write_zip(&archive, SPLIT_WORLD);

        assert_eq!(
            preview(server.path(), "world", &archive).unwrap(),
            UploadPreview {
                names: vec![
                    "world".to_string(),
                    "world_nether".to_string(),
                    "world_the_end".to_string()
                ],
                replaces: vec!["world".to_string()],
            }
        );
        // Nothing was extracted or changed.
        assert_eq!(entry_names(server.path()), vec!["world"]);
        assert_eq!(read(&server.path().join("world").join("level.dat")), "live");
    }

    #[test]
    fn preview_names_a_single_world_after_the_zip_or_folder() {
        let server = tempfile::tempdir().unwrap();
        fs::create_dir_all(server.path().join("Skyblock")).unwrap();
        let source = tempfile::tempdir().unwrap();
        let archive = source.path().join("Skyblock.zip");
        write_zip(&archive, &[("Skyblock Map/level.dat", "nbt")]);
        assert_eq!(
            preview(server.path(), "world", &archive).unwrap(),
            UploadPreview {
                names: vec!["Skyblock".to_string()],
                replaces: vec!["Skyblock".to_string()],
            }
        );

        let folder = source.path().join("Lobby");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("level.dat"), "nbt").unwrap();
        assert_eq!(
            preview(server.path(), "world", &folder).unwrap(),
            UploadPreview {
                names: vec!["Lobby".to_string()],
                replaces: vec![],
            }
        );
    }

    #[test]
    fn preview_refuses_a_zip_with_no_world() {
        let server = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let archive = source.path().join("maps.zip");
        write_zip(&archive, &[("notes/readme.txt", "hi")]);
        assert_eq!(
            preview(server.path(), "world", &archive).unwrap_err(),
            UNRECOGNIZED_WORLD_ZIP
        );
    }

    #[test]
    fn upload_clears_a_staging_folder_left_by_an_interrupted_upload() {
        let server = tempfile::tempdir().unwrap();
        let leftover = server.path().join(".old.mserve-upload");
        fs::create_dir_all(&leftover).unwrap();
        fs::write(leftover.join("level.dat"), "partial").unwrap();
        let source = tempfile::tempdir().unwrap();
        let archive = source.path().join("fresh.zip");
        write_zip(&archive, &[("level.dat", "nbt")]);
        upload_server_item_blocking(&UploadItemPayload {
            directory: server.path().to_string_lossy().to_string(),
            item_type: "world".to_string(),
            source_path: archive.to_string_lossy().to_string(),
        })
        .unwrap();
        assert_eq!(entry_names(server.path()), vec!["fresh"]);
    }
}
