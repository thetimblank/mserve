mod replace;
mod storage;
#[cfg(test)]
mod test_support;
mod upload;
#[cfg(test)]
mod upload_tests;
mod world_export;
mod world_zip;

use super::super::support::{
    list_backups, list_datapacks, list_mods, list_plugins, list_worlds_with, remove_item_to_trash,
    subfolder_worlds, toggle_item_activation, unbacked_worlds,
};
use super::super::{ItemActionPayload, ServerScanResult, ToggleItemPayload};
use super::run_blocking;
use std::fs;
use std::path::{Path, PathBuf};

pub(in crate::app) use storage::*;
pub(in crate::app) use upload::*;
pub(in crate::app) use world_export::*;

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
        let found = subfolder_worlds(&directory_path);
        let worlds = list_worlds_with(&directory_path, &found);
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
            unbacked_worlds: unbacked_worlds(&found),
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
