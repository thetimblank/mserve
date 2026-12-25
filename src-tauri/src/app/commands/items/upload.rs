//! Uploads a plugin, mod, datapack or world into a server.

use super::replace::{SystemTrash, install_staged};
use super::world_zip::world_zip_plan;
use super::{has_zip_extension, remove_path};
use crate::app::commands::run_blocking;
use crate::app::support::{
    copy_dir_filtered, ensure_item_root_reachable, extract_zip_to_directory, forget_content_meta,
    is_simple_relative_name, item_roots, launch_level_name, level_name, nested_level_folders,
    subfolder_worlds,
};
use crate::app::{UploadItemPayload, UploadPreview};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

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
    ensure_item_root_reachable(&server_directory, item_type)?;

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

/// A world upload lands directly in the folder worlds are kept in, so it can't
/// replace a world in a subfolder. Refused rather than adding a world under its
/// name that the server never loads.
fn refuse_nested_level(
    upload: &UploadTarget,
    item_type: &str,
    names: &[String],
) -> Result<(), String> {
    if item_type != "world" {
        return Ok(());
    }
    let named = |folder: &Path| {
        let leaf = folder.file_name()?.to_str()?;
        names
            .iter()
            .any(|name| name.eq_ignore_ascii_case(leaf))
            .then(|| folder.to_string_lossy().replace('\\', "/"))
    };
    let level = level_name(&upload.server_directory, &upload.server_directory);
    if let Some(folder) = nested_level_folders(&level)
        .iter()
        .find_map(|folder| named(folder))
    {
        let setting = if launch_level_name(&upload.server_directory).is_some() {
            "a launch option"
        } else {
            "level-name"
        };
        return Err(format!(
            "This server loads its world from \"{folder}\" ({setting}), a subfolder mserve can't upload into. Copy the world into that folder by hand."
        ));
    }
    let found = subfolder_worlds(&upload.server_directory);
    // Ones that aren't backed up count too, unless the upload has a place of its
    // own: replacing a world directly here, or the server's main world. Worlds
    // kept outside the server folder may be another server's.
    let level_leaf = Path::new(&level).file_name();
    let unprotected = found.unprotected.iter().filter(|folder| {
        found.base.starts_with(&upload.server_directory)
            && folder.file_name().is_some_and(|leaf| {
                !upload.target_root.join(leaf).exists()
                    && level_leaf.is_none_or(|level| !level.eq_ignore_ascii_case(leaf))
            })
    });
    if let Some(folder) = found
        .live
        .iter()
        .chain(unprotected)
        .find_map(|folder| named(folder))
    {
        return Err(format!(
            "This server has a world at \"{folder}\", a subfolder mserve can't upload into. Copy the world into that folder by hand, or rename the upload."
        ));
    }
    Ok(())
}

/// Lists what an upload would install and replace, without changing anything,
/// so the UI can ask before an existing world is replaced.
pub(super) fn preview_server_item_upload_blocking(
    payload: &UploadItemPayload,
) -> Result<UploadPreview, String> {
    let upload = resolve_upload(payload)?;
    let names: Vec<String> = upload_plan(&upload)?
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    refuse_nested_level(&upload, &payload.item_type, &names)?;
    let replaces = names
        .iter()
        .filter(|name| upload.target_root.join(name).exists())
        .cloned()
        .collect();
    Ok(UploadPreview { names, replaces })
}

pub(super) fn upload_server_item_blocking(payload: &UploadItemPayload) -> Result<(), String> {
    let upload = resolve_upload(payload)?;
    let plan = upload_plan(&upload)?;
    let names = plan
        .iter()
        .map(|(_, name)| name.clone())
        .collect::<Vec<_>>();
    refuse_nested_level(&upload, &payload.item_type, &names)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_world_named_like_a_level_in_a_subfolder_is_not_uploaded_beside_it() {
        let server = tempfile::tempdir().unwrap();
        fs::write(
            server.path().join("server.properties"),
            "level-name=maps/survival\n",
        )
        .unwrap();
        let source = tempfile::tempdir().unwrap();
        let upload = |name: &str| {
            let folder = source.path().join(name);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("level.dat"), "new").unwrap();
            UploadItemPayload {
                directory: server.path().to_string_lossy().to_string(),
                item_type: "world".to_string(),
                source_path: folder.to_string_lossy().to_string(),
            }
        };

        let level = upload("survival");
        let error = preview_server_item_upload_blocking(&level).unwrap_err();
        assert!(error.contains("maps/survival"), "{error}");
        assert_eq!(upload_server_item_blocking(&level).unwrap_err(), error);
        assert!(!server.path().join("survival").exists());

        upload_server_item_blocking(&upload("creative")).unwrap();
        assert!(server.path().join("creative").join("level.dat").is_file());
    }

    #[test]
    fn a_world_is_uploaded_into_a_container_outside_the_server_folder() {
        // BUG-115
        let parent = tempfile::tempdir().unwrap();
        let server = parent.path().join("server");
        let shared = parent.path().join("shared");
        fs::create_dir_all(&server).unwrap();
        fs::write(
            server.join("mserve.json"),
            serde_json::json!({ "custom_flags": ["--universe", "../shared"] }).to_string(),
        )
        .unwrap();
        let source = parent.path().join("lobby");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("level.dat"), "new").unwrap();
        let payload = UploadItemPayload {
            directory: server.to_string_lossy().to_string(),
            item_type: "world".to_string(),
            source_path: source.to_string_lossy().to_string(),
        };

        // Its drive isn't connected.
        for error in [
            preview_server_item_upload_blocking(&payload).unwrap_err(),
            upload_server_item_blocking(&payload).unwrap_err(),
        ] {
            assert!(error.contains("world folder"), "{error}");
        }
        assert!(!shared.exists());

        fs::create_dir_all(&shared).unwrap();
        upload_server_item_blocking(&payload).unwrap();
        assert!(shared.join("lobby").join("level.dat").is_file());
        assert!(!server.join("lobby").exists());
    }

    #[test]
    fn a_world_named_like_a_plugin_world_in_a_subfolder_is_not_uploaded_beside_it() {
        let server = tempfile::tempdir().unwrap();
        // A live world, and a copy that mustn't block an upload.
        for folder in ["maps/arena", "backups/lobby"] {
            fs::create_dir_all(server.path().join(folder)).unwrap();
            fs::write(server.path().join(folder).join("level.dat"), "nbt").unwrap();
        }
        let source = tempfile::tempdir().unwrap();
        let upload = |name: &str| {
            let folder = source.path().join(name);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("level.dat"), "new").unwrap();
            UploadItemPayload {
                directory: server.path().to_string_lossy().to_string(),
                item_type: "world".to_string(),
                source_path: folder.to_string_lossy().to_string(),
            }
        };

        let error = upload_server_item_blocking(&upload("Arena")).unwrap_err();
        assert!(error.contains("maps/arena"), "{error}");
        assert!(!server.path().join("Arena").exists());

        upload_server_item_blocking(&upload("lobby")).unwrap();
        assert!(server.path().join("lobby").join("level.dat").is_file());

        // Two plugin worlds with one name aren't backed up, and aren't replaced
        // by an upload either. A copy of a world that is directly here, or of
        // the main world, doesn't keep that one from being uploaded.
        for folder in ["maps/duel", "minigames/duel", "saves/lobby", "saves/world"] {
            fs::create_dir_all(server.path().join(folder)).unwrap();
            fs::write(server.path().join(folder).join("level.dat"), "nbt").unwrap();
        }
        let error = upload_server_item_blocking(&upload("duel")).unwrap_err();
        assert!(error.contains("maps/duel"), "{error}");
        assert!(!server.path().join("duel").exists());
        upload_server_item_blocking(&upload("lobby")).unwrap();
        upload_server_item_blocking(&upload("world")).unwrap();
    }
}
