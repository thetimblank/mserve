//! The Toybox tab's data (`.mserve-toybox.json`, see `support/toybox.rs`):
//! which actions are pinned to the Overview. It is mserve's own bookkeeping,
//! never read by the server, so it saves while the server runs (no staging).

use super::super::support::{
    ServerToybox, ServerToyboxPatch, read_server_toybox, update_server_toybox,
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
