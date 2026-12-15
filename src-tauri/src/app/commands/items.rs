use super::super::support::{
    add_path_to_zip, copy_dir_filtered, extract_zip_to_directory, forget_content_meta, home_dir,
    is_simple_relative_name, item_roots, list_backups, list_datapacks, list_mods, list_plugins,
    list_worlds, path_size_bytes, remove_item_to_trash, resolve_item_locations,
    toggle_item_activation,
};
use super::super::{
    DiskSpaceInfo, ExportWorldResult, ItemActionPayload, ServerScanResult, ServerStorageInfo,
    ToggleItemPayload, UploadItemPayload,
};
use super::run_blocking;
use std::fs;
use std::path::{Path, PathBuf};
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
pub(in crate::app) async fn upload_server_item(payload: UploadItemPayload) -> Result<(), String> {
    run_blocking(move || upload_server_item_blocking(&payload)).await
}

fn upload_server_item_blocking(payload: &UploadItemPayload) -> Result<(), String> {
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
    fs::create_dir_all(&target_root).map_err(|err| err.to_string())?;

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

    // Build the new item next to its destination first, so a failed copy or
    // extraction never costs the existing item.
    let staging = target_root.join(format!(".{target_name}.mserve-upload"));
    remove_path(&staging);
    let staged = if source_path.is_dir() {
        copy_dir_filtered(&source_path, &staging)
    } else if is_world_zip {
        extract_zip_to_directory(&source_path, &staging)
    } else {
        fs::copy(&source_path, &staging)
            .map(|_| ())
            .map_err(|err| err.to_string())
    };
    if let Err(err) = staged {
        remove_path(&staging);
        return Err(err);
    }
    let items = if is_world_zip {
        world_zip_items(&staging, target_name)
    } else {
        Ok(vec![(staging.clone(), target_name.to_string())])
    };
    let installed = items.and_then(|items| install_staged(&target_root, &items));
    // Whatever was not installed: a wrapper folder, `__MACOSX`, loose files.
    remove_path(&staging);
    let (names, warning) = installed?;

    // Any catalog provenance recorded for the old files no longer applies.
    for name in &names {
        forget_content_meta(&server_directory, item_type, name);
    }
    warning.map_or(Ok(()), Err)
}

const UNRECOGNIZED_WORLD_ZIP: &str = "This zip does not look like a Minecraft world. Expected a level.dat at the top of the zip, or world folders such as world, world_nether and world_the_end (each with a level.dat, or a DIM-1 or DIM1 folder), optionally inside one folder.";

/// Works out which folders of an extracted world zip to install, and under
/// which name at the server root:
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
fn world_zip_items(extracted: &Path, zip_name: &str) -> Result<Vec<(PathBuf, String)>, String> {
    let mut root = extracted.to_path_buf();
    let mut folders = child_folders(&root)?;
    if !is_world_folder(&root) && folders.len() == 1 && !is_world_folder(&folders[0]) {
        root = folders.remove(0);
        folders = child_folders(&root)?;
    }
    if is_world_folder(&root) {
        return Ok(vec![(root, zip_name.to_string())]);
    }

    // Extras shipped next to a map (a resource pack, screenshots) are not
    // worlds and are left out, like loose files.
    folders.retain(|folder| is_world_folder(folder));
    if folders.is_empty() {
        return Err(UNRECOGNIZED_WORLD_ZIP.to_string());
    }
    if let [folder] = folders.as_slice()
        && folder.join("level.dat").is_file()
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

/// A world folder: it has a `level.dat`, or (for a world or a Bukkit-style
/// dimension folder without one) a Nether or End dimension folder.
fn is_world_folder(path: &Path) -> bool {
    path.join("level.dat").is_file() || path.join("DIM-1").is_dir() || path.join("DIM1").is_dir()
}

/// The sub-folders of `directory`, sorted, without macOS `__MACOSX` metadata.
fn child_folders(directory: &Path) -> Result<Vec<PathBuf>, String> {
    let mut folders: Vec<PathBuf> = fs::read_dir(directory)
        .map_err(|err| err.to_string())?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name() != "__MACOSX")
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();
    Ok(folders)
}

/// One item `install_staged` has moved: the old item it displaced (now in the
/// holding folder), and whether the new item reached `destination`.
struct Install {
    destination: PathBuf,
    replaced: Option<PathBuf>,
    in_place: bool,
}

/// Moves each staged item into `target_root` under its name, all or nothing.
/// Items being replaced first move, under their own names, into a
/// `.mserve-replaced` holding folder (no world scan or server loader looks
/// inside it). Once every new item is in place the old ones go to the trash.
/// If a move fails, or the trash refuses the first old item, everything is put
/// back before the error is returned. Returns the installed names, plus
/// a message when the upload landed but some old item could not be trashed.
fn install_staged(
    target_root: &Path,
    items: &[(PathBuf, String)],
) -> Result<(Vec<String>, Option<String>), String> {
    let holding = unused_path(target_root, ".mserve-replaced");
    let mut installs: Vec<Install> = vec![];
    for (staged, name) in items {
        let destination = target_root.join(name);
        let mut install = Install {
            destination,
            replaced: None,
            in_place: false,
        };
        if install.destination.exists() {
            let replaced = holding.join(name);
            if let Err(err) = fs::create_dir_all(&holding)
                .and_then(|()| fs::rename(&install.destination, &replaced))
            {
                let message = format!("Could not replace the existing \"{name}\": {err}");
                return Err(undo_installs(&holding, &installs, message));
            }
            install.replaced = Some(replaced);
        }
        let moved = fs::rename(staged, &install.destination);
        install.in_place = moved.is_ok();
        installs.push(install);
        if let Err(err) = moved {
            let message = format!("Could not install \"{name}\": {err}");
            return Err(undo_installs(&holding, &installs, message));
        }
    }

    // Once one old item is in the trash the upload can't be undone, so later
    // trash failures leave those old items in the holding folder instead.
    let mut trashed_any = false;
    let mut kept = vec![];
    for install in &installs {
        let Some(replaced) = &install.replaced else {
            continue;
        };
        let name = file_name_lossy(&install.destination);
        match trash::delete(replaced) {
            Ok(()) => trashed_any = true,
            Err(err) if !trashed_any => {
                let message = format!("Could not replace the existing \"{name}\": {err}");
                return Err(undo_installs(&holding, &installs, message));
            }
            Err(_) => kept.push(name),
        }
    }
    let _ = fs::remove_dir(&holding);

    let names = items.iter().map(|(_, name)| name.clone()).collect();
    let warning = (!kept.is_empty()).then(|| {
        format!(
            "Uploaded, but an old copy could not be moved to the trash: {}.",
            kept_in_holding(&kept, &holding)
        )
    });
    Ok((names, warning))
}

/// Undoes `install_staged`'s moves, newest first: each new item is removed
/// (its upload source is untouched) and the old one moved back. Returns
/// `message`, plus where any old item that could not be moved back is.
fn undo_installs(holding: &Path, installs: &[Install], message: String) -> String {
    let mut stranded = vec![];
    for install in installs.iter().rev() {
        if install.in_place {
            remove_path(&install.destination);
        }
        if let Some(replaced) = &install.replaced
            && fs::rename(replaced, &install.destination).is_err()
        {
            stranded.push(file_name_lossy(&install.destination));
        }
    }
    let _ = fs::remove_dir(holding);
    if stranded.is_empty() {
        return message;
    }
    format!(
        "{message}. Not everything could be put back: {}.",
        kept_in_holding(&stranded, holding)
    )
}

/// Points the user to old items left in the holding folder.
fn kept_in_holding(names: &[String], holding: &Path) -> String {
    let (verb, pronoun) = if names.len() == 1 {
        ("is", "it")
    } else {
        ("are", "them")
    };
    format!(
        "the old {} {verb} kept in the \"{}\" folder next to {pronoun}",
        quoted_list(names),
        file_name_lossy(holding)
    )
}

/// `directory/name`, or `directory/name-2`, `-3`… when that already exists, so
/// an old item kept from an earlier upload is never overwritten.
fn unused_path(directory: &Path, name: &str) -> PathBuf {
    let mut path = directory.join(name);
    let mut counter = 2;
    while path.exists() {
        path = directory.join(format!("{name}-{counter}"));
        counter += 1;
    }
    path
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

    #[test]
    fn a_failed_install_puts_every_replaced_item_back() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        fs::create_dir_all(root.join("world")).unwrap();
        fs::write(root.join("world").join("level.dat"), "old").unwrap();
        fs::create_dir_all(root.join("staged")).unwrap();
        fs::write(root.join("staged").join("level.dat"), "new").unwrap();

        let items = [
            (root.join("staged"), "world".to_string()),
            (root.join("missing"), "world_nether".to_string()),
        ];
        let err = install_staged(root, &items).unwrap_err();
        assert!(err.starts_with("Could not install \"world_nether\""));
        assert_eq!(read(&root.join("world").join("level.dat")), "old");
        assert_eq!(entry_names(root), vec!["world"]);
    }
}
