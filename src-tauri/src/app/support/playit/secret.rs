//! The playit.gg account secret on disk.

use std::path::PathBuf;
use tauri::Manager;

/// Path to the global playit agent secret (`<app local data>/playit/secret.key`).
pub(in crate::app) fn secret_file_path(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path()
        .app_local_data_dir()
        .ok()
        .map(|dir| dir.join("playit").join("secret.key"))
}

/// Reads the stored agent secret, if the account has been claimed.
pub(in crate::app) fn read_secret(app: &tauri::AppHandle) -> Option<String> {
    let path = secret_file_path(app)?;
    let secret = std::fs::read_to_string(path).ok()?;
    let trimmed = secret.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

pub(super) fn write_secret(app: &tauri::AppHandle, secret: &str) -> Result<(), String> {
    let path = secret_file_path(app).ok_or("Could not resolve the app data directory.")?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // The secret grants control of the playit account: owner-only on Unix.
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        options.mode(0o600);
        // `mode` only applies on creation; tighten a file left by older builds.
        if path.exists() {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                .map_err(|err| err.to_string())?;
        }
    }
    let mut file = options.open(&path).map_err(|err| err.to_string())?;
    std::io::Write::write_all(&mut file, secret.trim().as_bytes()).map_err(|err| err.to_string())
}

/// Removes the stored secret so the install can be re-claimed.
pub(in crate::app) fn clear_secret(app: &tauri::AppHandle) -> Result<(), String> {
    if let Some(path) = secret_file_path(app)
        && path.exists()
    {
        std::fs::remove_file(path).map_err(|err| err.to_string())?;
    }
    Ok(())
}

/// True once a global playit account secret is stored.
pub(in crate::app) fn is_claimed(app: &tauri::AppHandle) -> bool {
    read_secret(app).is_some()
}
