//! Exports a world as a zip.

use crate::app::commands::run_blocking;
use crate::app::support::{
    add_path_to_zip, is_simple_relative_name, nested_world_folder, resolve_item_locations,
};
use crate::app::{ExportWorldResult, ItemActionPayload};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::Manager;
use walkdir::WalkDir;
use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

/// Start of the error for a custom export folder that is gone. The frontend
/// matches on it to offer a link to the setting (`lib/export-folder.ts`).
const EXPORT_FOLDER_MISSING: &str = "The export folder does not exist";

/// The OS Downloads folder (localized and redirected ones included), which is
/// where exports go until the user picks another folder.
fn default_export_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path().download_dir().map_err(|_| {
        "Could not find your Downloads folder. Choose an export folder in Settings.".to_string()
    })
}

#[tauri::command]
pub(in crate::app) fn get_default_export_dir(app: tauri::AppHandle) -> Result<String, String> {
    Ok(default_export_dir(&app)?.to_string_lossy().to_string())
}

/// Where an export goes: the chosen folder, which must already exist, or else
/// the default folder, which is created when missing.
fn resolve_export_dir(
    custom: Option<&str>,
    default_dir: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<PathBuf, String> {
    if let Some(custom) = custom.map(str::trim).filter(|value| !value.is_empty()) {
        let dir = PathBuf::from(custom);
        if !dir.is_dir() {
            return Err(format!(
                "{EXPORT_FOLDER_MISSING}: {custom}. Choose another one in Settings."
            ));
        }
        return Ok(dir);
    }
    let dir = default_dir()?;
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    Ok(dir)
}

#[tauri::command]
pub(in crate::app) async fn export_server_world(
    app: tauri::AppHandle,
    payload: ItemActionPayload,
    export_dir: Option<String>,
) -> Result<ExportWorldResult, String> {
    run_blocking(move || {
        let target = resolve_export_dir(export_dir.as_deref(), || default_export_dir(&app))?;
        export_server_world_blocking(&payload, &target)
    })
    .await
}

fn export_server_world_blocking(
    payload: &ItemActionPayload,
    target_dir: &Path,
) -> Result<ExportWorldResult, String> {
    if payload.item_type != "world" {
        return Err("Export is only supported for worlds.".to_string());
    }

    let directory = PathBuf::from(payload.directory.trim());
    if !directory.exists() || !directory.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }

    let file = payload.file.trim();
    let world_path = match nested_world_folder(&directory, "world", file) {
        Some(nested) => nested,
        None => {
            if !is_simple_relative_name(file) {
                return Err("Invalid world path.".to_string());
            }
            let (active_path, inactive_path) = resolve_item_locations(&directory, "world", file)?;
            if active_path.exists() {
                active_path
            } else if inactive_path.exists() {
                inactive_path
            } else {
                return Err("World folder not found.".to_string());
            }
        }
    };

    if !world_path.is_dir() {
        return Err("World export expects a directory.".to_string());
    }

    let timestamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    // `maps/survival` exports as `survival-<time>.zip`.
    let name = file.rsplit('/').next().unwrap_or(file);
    let zip_path = target_dir.join(format!("{name}-{timestamp}.zip"));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn no_default() -> Result<PathBuf, String> {
        Err("no default".to_string())
    }

    #[test]
    fn a_custom_folder_is_used_as_is() {
        let dir = tempfile::tempdir().unwrap();
        let resolved = resolve_export_dir(dir.path().to_str(), no_default).unwrap();
        assert_eq!(resolved, dir.path());
    }

    #[test]
    fn a_missing_custom_folder_is_an_error_and_is_not_created() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("gone");
        let err = resolve_export_dir(missing.to_str(), no_default).unwrap_err();
        assert!(err.starts_with(EXPORT_FOLDER_MISSING), "{err}");
        assert!(!missing.exists());
    }

    #[test]
    fn a_file_is_not_an_export_folder() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file.txt");
        fs::write(&file, "x").unwrap();
        assert!(resolve_export_dir(file.to_str(), no_default).is_err());
    }

    #[test]
    fn the_default_folder_is_created_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join("Downloads");
        for custom in [None, Some(""), Some("   ")] {
            let resolved = resolve_export_dir(custom, || Ok(downloads.clone())).unwrap();
            assert_eq!(resolved, downloads);
            assert!(downloads.is_dir());
            fs::remove_dir(&downloads).unwrap();
        }
    }

    #[test]
    fn exports_the_world_zip_into_the_target_folder() {
        let server = tempfile::tempdir().unwrap();
        let world = server.path().join("world");
        fs::create_dir_all(world.join("region")).unwrap();
        fs::write(world.join("level.dat"), "data").unwrap();
        fs::write(world.join("session.lock"), "lock").unwrap();
        let target = tempfile::tempdir().unwrap();

        let payload = ItemActionPayload {
            directory: server.path().to_string_lossy().to_string(),
            item_type: "world".to_string(),
            file: "world".to_string(),
        };
        let result = export_server_world_blocking(&payload, target.path()).unwrap();

        let zip_path = PathBuf::from(&result.path);
        assert_eq!(zip_path.parent().unwrap(), target.path());
        let archive = zip::ZipArchive::new(fs::File::open(zip_path).unwrap()).unwrap();
        let names: Vec<_> = archive.file_names().map(str::to_string).collect();
        assert!(
            names.iter().any(|name| name.ends_with("level.dat")),
            "{names:?}"
        );
        assert!(!names.iter().any(|name| name.ends_with("session.lock")));
    }

    #[test]
    fn exports_a_world_in_a_subfolder_under_its_own_name() {
        let server = tempfile::tempdir().unwrap();
        fs::write(
            server.path().join("server.properties"),
            "level-name=maps/survival\n",
        )
        .unwrap();
        let world = server.path().join("maps").join("survival");
        fs::create_dir_all(&world).unwrap();
        fs::write(world.join("level.dat"), "data").unwrap();
        let target = tempfile::tempdir().unwrap();

        let payload = ItemActionPayload {
            directory: server.path().to_string_lossy().to_string(),
            item_type: "world".to_string(),
            file: "maps/survival".to_string(),
        };
        let result = export_server_world_blocking(&payload, target.path()).unwrap();

        let zip_path = PathBuf::from(&result.path);
        assert_eq!(zip_path.parent().unwrap(), target.path());
        let name = zip_path.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with("survival"), "{name}");
        let archive = zip::ZipArchive::new(fs::File::open(&zip_path).unwrap()).unwrap();
        assert!(archive.file_names().any(|name| name.ends_with("level.dat")));
    }
}
