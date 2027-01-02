//! The playit.gg account secret on disk.

use crate::app::support::replace_file_with;
use std::io::Write;
use std::path::{Path, PathBuf};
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
    write_secret_file(&path, secret)
}

fn write_secret_file(path: &Path, secret: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }

    // The secret grants control of the playit account: owner-only on Unix, also
    // when it replaces a file that older builds left readable by others.
    #[cfg(unix)]
    let permissions = {
        use std::os::unix::fs::PermissionsExt;
        Some(std::fs::Permissions::from_mode(0o600))
    };
    #[cfg(not(unix))]
    let permissions = None;
    replace_file_with(path, permissions, |file| {
        file.write_all(secret.trim().as_bytes())
    })
    .map_err(|err| err.to_string())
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_new_key_never_writes_into_the_old_key_file() {
        // (BUG-126) A second name for the file shows what an in-place write,
        // which a crash can cut off, would do to it.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playit").join("secret.key");
        write_secret_file(&path, "old-key").unwrap();
        fs::hard_link(&path, dir.path().join("original")).unwrap();

        write_secret_file(&path, " new-key\n").unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"new-key");
        assert_eq!(fs::read(dir.path().join("original")).unwrap(), b"old-key");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn the_key_is_owner_only_even_over_a_wider_file() {
        // (BUG-126)
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.key");
        let mode = || fs::metadata(&path).unwrap().permissions().mode() & 0o777;

        write_secret_file(&path, "key").unwrap();
        assert_eq!(mode(), 0o600);

        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        write_secret_file(&path, "key").unwrap();
        assert_eq!(mode(), 0o600);
    }
}
