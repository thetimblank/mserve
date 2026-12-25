//! Installs a Modrinth file into a server.

use super::types::{InstallModrinthFilePayload, InstallModrinthFileResult};
use crate::app::commands::run_blocking;
use crate::app::support::{
    Checksum, ContentItemMeta, download_to_file, ensure_item_root_reachable, http_client,
    is_simple_relative_name, item_roots, move_file_with_fallback, record_content_meta, scratch_dir,
};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

const MODRINTH_CDN_HOST: &str = "cdn.modrinth.com";

fn is_modrinth_cdn_url(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|parsed| {
        parsed.scheme() == "https" && parsed.host_str() == Some(MODRINTH_CDN_HOST)
    })
}

/// The install target must be a bare file name with the right extension for
/// its slot (plugins/mods are jars, datapacks are zips).
fn validate_install_file_name(item_type: &str, file_name: &str) -> Result<(), String> {
    if !is_simple_relative_name(file_name) {
        return Err("Invalid file name.".to_string());
    }
    let lowered = file_name.to_lowercase();
    let valid = match item_type {
        "plugin" | "mod" => lowered.ends_with(".jar"),
        "datapack" => lowered.ends_with(".zip"),
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(format!(
            "Unexpected file type for a {item_type}: {file_name}"
        ))
    }
}

#[tauri::command]
pub(in crate::app) async fn install_modrinth_file(
    payload: InstallModrinthFilePayload,
) -> Result<InstallModrinthFileResult, String> {
    run_blocking(move || install_modrinth_file_blocking(&payload)).await
}

fn install_modrinth_file_blocking(
    payload: &InstallModrinthFilePayload,
) -> Result<InstallModrinthFileResult, String> {
    let directory = PathBuf::from(payload.directory.trim());
    if !directory.exists() || !directory.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }

    let item_type = payload.item_type.trim();
    let file_name = payload.file_name.trim();
    validate_install_file_name(item_type, file_name)?;

    if !is_modrinth_cdn_url(&payload.url) {
        return Err("Downloads are only allowed from the Modrinth CDN.".to_string());
    }

    ensure_item_root_reachable(&directory, item_type)?;

    // Download into a staging file (verifying the sha512 as it streams), then
    // move it into place so a failed download never touches the server.
    let staging_dir = scratch_dir("modrinth-downloads")?;
    let nonce = chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default();
    let temp_path = staging_dir.join(format!("{nonce}-{file_name}.part"));

    let client = http_client(Duration::from_secs(300))?;
    let checksum = Checksum::from_hex(Checksum::Sha512, payload.sha512.as_deref());
    let downloaded_bytes = download_to_file(
        &client,
        payload.url.trim(),
        &temp_path,
        checksum.as_ref(),
        |_, _| {},
    )?;

    let (active_root, _) = item_roots(&directory, item_type)?;
    let installed = fs::create_dir_all(&active_root)
        .map_err(|err| err.to_string())
        .and_then(|()| move_file_with_fallback(&temp_path, &active_root.join(file_name)));
    if let Err(err) = installed {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }

    record_content_meta(
        &directory,
        item_type,
        file_name,
        ContentItemMeta {
            name: payload.name.trim().to_string(),
            project_id: payload.project_id.trim().to_string(),
            version_id: payload.version_id.trim().to_string(),
            page_url: payload.page_url.trim().to_string(),
            source: "modrinth".to_string(),
        },
    )?;

    Ok(InstallModrinthFileResult {
        file: file_name.to_string(),
        size_bytes: downloaded_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cdn_url_guard_rejects_other_hosts_and_schemes() {
        assert!(is_modrinth_cdn_url(
            "https://cdn.modrinth.com/data/abc/versions/1/plugin.jar"
        ));
        assert!(!is_modrinth_cdn_url("https://example.com/plugin.jar"));
        assert!(!is_modrinth_cdn_url("http://cdn.modrinth.com/plugin.jar"));
        assert!(!is_modrinth_cdn_url("not a url"));
    }

    #[test]
    fn install_file_names_are_validated_per_item_type() {
        assert!(validate_install_file_name("plugin", "worldedit.jar").is_ok());
        assert!(validate_install_file_name("datapack", "pack.zip").is_ok());
        assert!(validate_install_file_name("plugin", "pack.zip").is_err());
        assert!(validate_install_file_name("plugin", "../evil.jar").is_err());
        assert!(validate_install_file_name("world", "world.zip").is_err());
    }
}
