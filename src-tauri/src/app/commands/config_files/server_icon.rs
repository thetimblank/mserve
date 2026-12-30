//! The server icon (server-icon.png).

use crate::app::commands::run_blocking;
use crate::app::support::replace_file;
use std::fs;
use std::path::{Path, PathBuf};
use tauri::ipc::Response;

const SERVER_ICON_FILE_NAME: &str = "server-icon.png";
/// Minecraft only shows a `server-icon.png` that is exactly 64×64.
const SERVER_ICON_SIZE: u32 = 64;
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
/// A 64×64 RGBA image is 16 KiB raw, so a real icon PNG is far below this.
const MAX_SERVER_ICON_BYTES: usize = 256 * 1024;

/// Width and height from a PNG's IHDR chunk, which must directly follow the
/// signature. `None` when the bytes aren't a PNG.
fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || bytes[..8] != PNG_SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let read_u32 = |offset: usize| {
        bytes[offset..offset + 4]
            .try_into()
            .ok()
            .map(u32::from_be_bytes)
    };
    if read_u32(8)? != 13 {
        return None;
    }
    Some((read_u32(16)?, read_u32(20)?))
}

fn validate_server_icon(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > MAX_SERVER_ICON_BYTES {
        return Err("The server icon file is too large.".to_string());
    }
    match png_dimensions(bytes) {
        None => Err("The server icon must be a PNG image.".to_string()),
        Some((SERVER_ICON_SIZE, SERVER_ICON_SIZE)) => Ok(()),
        Some((width, height)) => Err(format!(
            "The server icon must be {SERVER_ICON_SIZE}×{SERVER_ICON_SIZE} pixels (got {width}×{height})."
        )),
    }
}

fn existing_server_directory(directory: &str) -> Result<PathBuf, String> {
    let directory_path = PathBuf::from(directory.trim());
    if !directory_path.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }
    Ok(directory_path)
}

/// Writes `server-icon.png` (the icon shown in the multiplayer list). The
/// frontend crops and scales the picked image; this only accepts a 64×64 PNG.
/// A failed write leaves the previous icon as it was.
#[tauri::command]
pub(in crate::app) fn set_server_icon(directory: String, png_bytes: Vec<u8>) -> Result<(), String> {
    let directory_path = existing_server_directory(&directory)?;
    validate_server_icon(&png_bytes)?;

    let target = directory_path.join(SERVER_ICON_FILE_NAME);
    replace_file(&target, &png_bytes)
        .map_err(|err| format!("Could not save the server icon: {err}"))
}

/// The current `server-icon.png` as a `data:image/png;base64,…` URL, or `None`
/// when the server has no icon (or the file isn't a PNG mserve can show).
#[tauri::command]
pub(in crate::app) fn get_server_icon(directory: String) -> Result<Option<String>, String> {
    let directory_path = existing_server_directory(&directory)?;
    let Some(bytes) = read_icon_png(&directory_path)? else {
        return Ok(None);
    };
    Ok(Some(png_data_url(&bytes)))
}

/// The bytes of `server-icon.png`, or `None` when it is missing, not a regular
/// file, too large, or not a PNG. Only a failed read of a real file is an error.
fn read_icon_png(directory: &Path) -> Result<Option<Vec<u8>>, String> {
    let path = directory.join(SERVER_ICON_FILE_NAME);
    let Ok(metadata) = fs::metadata(&path) else {
        return Ok(None);
    };
    if !metadata.is_file() || metadata.len() > MAX_SERVER_ICON_BYTES as u64 {
        return Ok(None);
    }
    let bytes = fs::read(&path).map_err(|err| err.to_string())?;
    Ok(png_dimensions(&bytes).is_some().then_some(bytes))
}

fn png_data_url(bytes: &[u8]) -> String {
    use base64::Engine as _;

    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    format!("data:image/png;base64,{encoded}")
}

/// `server-icon.png` as the `data:image/png;base64,…` favicon of a status
/// response (what the sleep listener sends). Like the server itself, it only
/// offers an icon that is exactly 64×64, since a client rejects any other size;
/// it never resizes. A missing or unreadable file, or one that isn't such a PNG,
/// is just no favicon.
pub(in crate::app) fn server_icon_favicon(directory: &Path) -> Option<String> {
    let bytes = read_icon_png(directory).ok().flatten()?;
    (png_dimensions(&bytes) == Some((SERVER_ICON_SIZE, SERVER_ICON_SIZE)))
        .then(|| png_data_url(&bytes))
}

/// Image types the icon picker accepts; the webview decodes them.
const SERVER_ICON_SOURCE_EXTENSIONS: [&str; 7] =
    ["png", "jpg", "jpeg", "webp", "gif", "bmp", "ico"];
/// Photos straight off a camera fit; anything bigger is not an icon source.
const MAX_SERVER_ICON_SOURCE_BYTES: u64 = 64 * 1024 * 1024;

fn validate_server_icon_source(path: &Path, size: u64) -> Result<(), String> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !SERVER_ICON_SOURCE_EXTENSIONS.contains(&extension.as_str()) {
        return Err("Pick a PNG, JPG, WebP, GIF, BMP or ICO image.".to_string());
    }
    if size > MAX_SERVER_ICON_SOURCE_BYTES {
        return Err("This image is too large. Pick one under 64 MB.".to_string());
    }
    Ok(())
}

/// Reads an image the user picked or dropped for the server icon, so the
/// webview can crop and scale it (a native drop only hands the frontend a
/// path). Returned as raw bytes, which reach JS as an `ArrayBuffer` instead of
/// a JSON number array. Only image extensions are read.
#[tauri::command]
pub(in crate::app) async fn read_server_icon_source(path: String) -> Result<Response, String> {
    run_blocking(move || {
        let path = PathBuf::from(path.trim());
        let metadata = fs::metadata(&path).map_err(|_| "Could not open that image.".to_string())?;
        if !metadata.is_file() {
            return Err("Could not open that image.".to_string());
        }
        validate_server_icon_source(&path, metadata.len())?;
        let bytes = fs::read(&path).map_err(|err| format!("Could not read that image: {err}"))?;
        Ok(Response::new(bytes))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::support::testkit::assert_a_refused_write_keeps;

    #[test]
    fn icon_source_accepts_common_image_types_only() {
        assert!(validate_server_icon_source(Path::new("a/photo.JPG"), 10).is_ok());
        assert!(validate_server_icon_source(Path::new("favicon.ico"), 10).is_ok());
        assert!(validate_server_icon_source(Path::new("notes.txt"), 10).is_err());
        assert!(validate_server_icon_source(Path::new("no-extension"), 10).is_err());
        assert!(
            validate_server_icon_source(Path::new("huge.png"), MAX_SERVER_ICON_SOURCE_BYTES + 1)
                .is_err()
        );
    }

    /// A minimal PNG header (signature + IHDR) for the given size. Enough for
    /// the validator, which only reads the IHDR dimensions.
    fn png_header(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = PNG_SIGNATURE.to_vec();
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        bytes
    }

    #[test]
    fn icon_validation_accepts_only_a_64_square_png() {
        assert!(validate_server_icon(&png_header(64, 64)).is_ok());
        assert!(
            validate_server_icon(&png_header(128, 128))
                .unwrap_err()
                .contains("128×128")
        );
        assert!(validate_server_icon(b"GIF89a not a png at all......").is_err());
        assert!(validate_server_icon(&[]).is_err());
        let mut huge = png_header(64, 64);
        huge.resize(MAX_SERVER_ICON_BYTES + 1, 0);
        assert!(validate_server_icon(&huge).is_err());
    }

    #[test]
    fn icon_round_trips_as_a_data_url() {
        let dir = tempfile::tempdir().unwrap();
        let directory = dir.path().to_string_lossy().to_string();
        assert_eq!(get_server_icon(directory.clone()).unwrap(), None);

        let png = png_header(64, 64);
        set_server_icon(directory.clone(), png.clone()).unwrap();
        assert_eq!(
            std::fs::read(dir.path().join("server-icon.png")).unwrap(),
            png
        );
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

        let url = get_server_icon(directory.clone()).unwrap().unwrap();
        assert!(url.starts_with("data:image/png;base64,iVBORw0KGgo"));

        // A rejected icon leaves the previous one in place.
        assert!(set_server_icon(directory, png_header(32, 32)).is_err());
        assert_eq!(
            std::fs::read(dir.path().join("server-icon.png")).unwrap(),
            png
        );
    }

    #[test]
    fn saving_the_icon_does_not_use_a_fixed_temp_name() {
        // (BUG-090) Something else already has the old temp name.
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("server-icon.png.tmp")).unwrap();

        set_server_icon(dir.path().to_string_lossy().into(), png_header(64, 64)).unwrap();
    }

    #[test]
    fn a_refused_icon_write_keeps_the_file() {
        // (BUG-090)
        let dir = tempfile::tempdir().unwrap();
        let icon = dir.path().join("server-icon.png");
        std::fs::write(&icon, b"previous icon").unwrap();

        assert_a_refused_write_keeps(&icon, || {
            set_server_icon(dir.path().to_string_lossy().into(), png_header(64, 64))
        });
    }

    #[test]
    fn the_favicon_is_a_data_url_of_a_64_square_png_only() {
        let dir = tempfile::tempdir().unwrap();
        // No file, no favicon.
        assert_eq!(server_icon_favicon(dir.path()), None);

        let icon = dir.path().join("server-icon.png");
        let png = png_header(64, 64);
        std::fs::write(&icon, &png).unwrap();
        let favicon = server_icon_favicon(dir.path()).unwrap();
        assert!(favicon.starts_with("data:image/png;base64,iVBORw0KGgo"));
        assert_eq!(
            Some(favicon),
            get_server_icon(dir.path().to_string_lossy().into()).unwrap()
        );

        // Not resized: a PNG of another size, or not a PNG at all, is skipped.
        std::fs::write(&icon, png_header(128, 128)).unwrap();
        assert_eq!(server_icon_favicon(dir.path()), None);
        std::fs::write(&icon, b"not a png").unwrap();
        assert_eq!(server_icon_favicon(dir.path()), None);
        // A directory in its place is no icon either.
        std::fs::remove_file(&icon).unwrap();
        std::fs::create_dir(&icon).unwrap();
        assert_eq!(server_icon_favicon(dir.path()), None);
    }

    #[test]
    fn get_icon_ignores_a_file_that_is_not_a_png() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("server-icon.png"), b"not a png").unwrap();
        assert_eq!(
            get_server_icon(dir.path().to_string_lossy().to_string()).unwrap(),
            None
        );
    }
}
