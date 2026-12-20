//! The Toybox tab's data (`.mserve-toybox.json`, see `support/toybox.rs`):
//! which actions are pinned to the Overview, the announcements, timers and
//! schedules the Toybox scheduler runs, and the custom buttons. It is mserve's own bookkeeping, never
//! read by the server, so it saves while the server runs (no staging). The
//! countdown commands drive the running scheduler (`support/toybox_scheduler.rs`).

use super::super::support::{
    ServerToybox, ServerToyboxPatch, read_server_toybox, update_server_toybox,
};
use super::super::support::{
    ServerToyboxSchedules, ServerToyboxSchedulesPatch, ToyboxCountdownView, ToyboxTimer,
    cancel_running_countdown, read_server_toybox_schedules, reload_toybox_schedules,
    start_toybox_countdown, toybox_countdowns, update_server_toybox_schedules,
    validate_toybox_timer,
};
use super::settings::managed_server_directory;
use std::path::Path;

/// The server's Toybox data. `pins` is `null` until the user changes a pin.
/// Errors when the sidecar exists but can't be read (in use, no permission).
#[tauri::command]
pub(in crate::app) fn get_server_toybox(directory: String) -> Result<ServerToybox, String> {
    read_server_toybox(Path::new(directory.trim()))
}

/// Saves the fields `patch` sets and keeps the rest of the file, unknown keys
/// included. Returns the saved data.
#[tauri::command]
pub(in crate::app) fn set_server_toybox(
    directory: String,
    patch: ServerToyboxPatch,
) -> Result<ServerToybox, String> {
    let directory_path = managed_server_directory(&directory)?;
    update_server_toybox(&directory_path, patch)
}

/// The server's announcements, countdown timers, schedules and custom buttons.
#[tauri::command]
pub(in crate::app) fn get_server_toybox_schedules(
    directory: String,
) -> Result<ServerToyboxSchedules, String> {
    read_server_toybox_schedules(Path::new(directory.trim()))
}

/// Saves the lists `patch` sets, also while the server runs: its scheduler
/// picks the change up at its next tick. Returns what is stored now.
#[tauri::command]
pub(in crate::app) fn set_server_toybox_schedules(
    directory: String,
    patch: ServerToyboxSchedulesPatch,
) -> Result<ServerToyboxSchedules, String> {
    let directory_path = managed_server_directory(&directory)?;
    let saved = update_server_toybox_schedules(&directory_path, patch)?;
    reload_toybox_schedules(&directory);
    Ok(saved)
}

/// Starts a countdown from `timer` (the editor's current values) on the
/// online server. Returns the countdowns running now.
#[tauri::command]
pub(in crate::app) fn start_toybox_timer(
    directory: String,
    timer: ToyboxTimer,
    app: tauri::AppHandle,
) -> Result<Vec<ToyboxCountdownView>, String> {
    validate_toybox_timer(&timer)?;
    start_toybox_countdown(&app, &directory, &timer)
}

/// Stops a running countdown without its end action.
#[tauri::command]
pub(in crate::app) fn cancel_toybox_countdown(
    directory: String,
    id: String,
    app: tauri::AppHandle,
) -> Result<Vec<ToyboxCountdownView>, String> {
    cancel_running_countdown(&app, &directory, &id)
}

/// The countdowns running on the server (none while it is offline).
#[tauri::command]
pub(in crate::app) fn get_toybox_countdowns(
    directory: String,
) -> Result<Vec<ToyboxCountdownView>, String> {
    Ok(toybox_countdowns(&directory))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_needs_a_managed_server_directory() {
        let dir = tempfile::tempdir().unwrap();
        let directory = dir.path().to_string_lossy().to_string();
        let patch = || ServerToyboxPatch {
            pins: Some(vec!["time-day".to_string()]),
        };
        assert!(set_server_toybox(directory.clone(), patch()).is_err());

        std::fs::write(dir.path().join("mserve.json"), r#"{"id":"srv"}"#).unwrap();
        let saved = set_server_toybox(directory.clone(), patch()).unwrap();
        assert_eq!(get_server_toybox(directory), Ok(saved));
    }
}
