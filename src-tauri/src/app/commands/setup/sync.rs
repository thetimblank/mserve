//! Syncs and repairs an existing mserve.json.

use super::{read_existing_config, resolve_sleep_idle_minutes, resolve_sleep_motd};
use crate::app::support::{
    RAM_MODE_AUTO, WHITELIST_JOIN_PROMPT_UNTIL_HANDLED, default_backup_policy,
    default_backup_scope, default_provider_for_file, default_synced_config, default_telemetry_host,
    default_telemetry_port, forget_pending_mserve, generate_server_id,
    has_required_mserve_json_fields, normalize_auto_backup_modes, normalize_custom_flags,
    normalize_provider, normalize_ram_mode, parse_mserve_top_level_object, resolve_repair_file,
    sanitize_mserve_value_config, synced_mserve_json_string, write_synced_mserve_json,
};
use crate::app::{RepairMserveJsonPayload, SyncMserveJsonResult, SyncedMserveConfig};
use std::fs;
use std::path::PathBuf;

#[tauri::command]
pub(in crate::app) fn sync_server_mserve_json(
    directory: String,
    id: Option<String>,
) -> Result<SyncMserveJsonResult, String> {
    let directory_str = directory.trim();
    if directory_str.is_empty() {
        return Err("Server directory is required.".to_string());
    }

    let directory_path = PathBuf::from(directory_str);
    if !directory_path.exists() || !directory_path.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }

    let mserve_path = directory_path.join("mserve.json");
    if !mserve_path.exists() {
        return Ok(SyncMserveJsonResult {
            status: "needs_setup".to_string(),
            message: "mserve.json is missing and needs to be rebuilt.".to_string(),
            config: Some(default_synced_config(&directory_path)),
            updated: false,
        });
    }

    let raw = fs::read_to_string(&mserve_path).map_err(|err| err.to_string())?;
    let Ok(object) = parse_mserve_top_level_object(&raw) else {
        return Ok(SyncMserveJsonResult {
            status: "needs_setup".to_string(),
            message: "The data found was invalid. Please rebuild mserve.json.".to_string(),
            config: Some(default_synced_config(&directory_path)),
            updated: false,
        });
    };

    // The file parsed, so the rebuild should start from what it holds rather
    // than from defaults. Keys this version doesn't know (a newer mserve's)
    // are ignored here and kept when the file is written back.
    if !has_required_mserve_json_fields(&object) {
        return Ok(SyncMserveJsonResult {
            status: "needs_setup".to_string(),
            message: "Required mserve.json fields are missing. Please rebuild mserve.json."
                .to_string(),
            config: Some(sanitize_mserve_value_config(&directory_path, &object)),
            updated: false,
        });
    }

    let mut normalized = sanitize_mserve_value_config(&directory_path, &object);
    // The app's id for a known server wins, as in a repair: telemetry is
    // recorded under the file's id and read back by the app's.
    if let Some(id) = id.filter(|value| !value.trim().is_empty()) {
        normalized.id = id;
    }
    let normalized_json = synced_mserve_json_string(&normalized, &object)?;

    let existing_trimmed = raw.trim();
    let normalized_trimmed = normalized_json.trim();
    let updated = existing_trimmed != normalized_trimmed;

    if updated {
        write_synced_mserve_json(&directory_path, &normalized)?;
    }

    Ok(SyncMserveJsonResult {
        status: "synced".to_string(),
        message: if updated {
            "mserve.json was validated and repaired.".to_string()
        } else {
            "mserve.json is valid.".to_string()
        },
        config: Some(normalized),
        updated,
    })
}

#[tauri::command]
pub(in crate::app) fn repair_server_mserve_json(
    payload: RepairMserveJsonPayload,
) -> Result<SyncMserveJsonResult, String> {
    let directory_str = payload.directory.trim();
    if directory_str.is_empty() {
        return Err("Server directory is required.".to_string());
    }

    let directory_path = PathBuf::from(directory_str);
    if !directory_path.exists() || !directory_path.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }

    let resolved_file = resolve_repair_file(&directory_path, &payload.file)?;
    let auto_backup = normalize_auto_backup_modes(payload.auto_backup);

    // Fields the repair form doesn't cover (identity, retention, tunnel, and
    // sleep when the caller omits it) carry over from the old file if it parses.
    let existing = read_existing_config(&directory_path);

    let custom_flags = normalize_custom_flags(payload.custom_flags);
    let provider = payload.provider.as_ref().map_or_else(
        || default_provider_for_file(&resolved_file),
        |value| normalize_provider(value, &resolved_file),
    );

    // The app's id for this server wins: a corrupt or id-less file would
    // otherwise get a fresh one and orphan its network membership and routes.
    let id = payload
        .id
        .filter(|value| !value.trim().is_empty())
        .or_else(|| existing.as_ref().map(|config| config.id.clone()))
        .unwrap_or_else(generate_server_id);

    let config = SyncedMserveConfig {
        id,
        file: resolved_file,
        ram: payload.ram.max(0.25),
        ram_mode: normalize_ram_mode(
            payload
                .ram_mode
                .as_deref()
                .or_else(|| existing.as_ref().map(|config| config.ram_mode.as_str())),
            RAM_MODE_AUTO,
        ),
        storage_limit: payload.storage_limit.max(1),
        auto_backup,
        auto_backup_interval: payload.auto_backup_interval.max(1),
        backup_policy: existing
            .as_ref()
            .map_or_else(default_backup_policy, |config| config.backup_policy.clone()),
        backup_max_count: existing
            .as_ref()
            .map_or(0, |config| config.backup_max_count),
        backup_max_age_days: existing
            .as_ref()
            .map_or(0, |config| config.backup_max_age_days),
        backup_scope: existing
            .as_ref()
            .map_or_else(default_backup_scope, |config| config.backup_scope.clone()),
        auto_restart: payload.auto_restart,
        sleep_enabled: payload
            .sleep_enabled
            .or_else(|| existing.as_ref().map(|config| config.sleep_enabled))
            .unwrap_or(false),
        sleep_idle_minutes: resolve_sleep_idle_minutes(
            payload
                .sleep_idle_minutes
                .or_else(|| existing.as_ref().map(|config| config.sleep_idle_minutes)),
        ),
        sleep_motd: resolve_sleep_motd(
            payload
                .sleep_motd
                .as_deref()
                .filter(|value| !value.trim().is_empty())
                .or_else(|| existing.as_ref().map(|config| config.sleep_motd.as_str())),
        ),
        custom_flags,
        java_installation: payload
            .java_installation
            .as_deref()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty()),
        telemetry_host: payload
            .telemetry_host
            .as_deref()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(default_telemetry_host),
        telemetry_port: payload
            .telemetry_port
            .filter(|value| *value > 0)
            .unwrap_or_else(|| default_telemetry_port(&directory_path, &provider.name)),
        provider,
        created_at: existing.as_ref().map_or_else(
            || chrono::Local::now().to_rfc3339(),
            |config| config.created_at.clone(),
        ),
        tunnel_enabled: existing
            .as_ref()
            .is_some_and(|config| config.tunnel_enabled),
        tunnel_id: existing
            .as_ref()
            .and_then(|config| config.tunnel_id.clone()),
        tunnel_address: existing
            .as_ref()
            .and_then(|config| config.tunnel_address.clone()),
        upnp_enabled: existing.as_ref().is_some_and(|config| config.upnp_enabled),
        rcon_enabled: existing.as_ref().is_none_or(|config| config.rcon_enabled),
        hosting_choice: existing
            .as_ref()
            .and_then(|config| config.hosting_choice.clone()),
        whitelist_join_prompt: existing.as_ref().map_or_else(
            || WHITELIST_JOIN_PROMPT_UNTIL_HANDLED.to_string(),
            |config| config.whitelist_join_prompt.clone(),
        ),
    };

    write_synced_mserve_json(&directory_path, &config)?;
    // The repair writes the values the user chose; mserve.json values staged
    // against the old file would overwrite them on the next start.
    if let Err(err) = forget_pending_mserve(&directory_path) {
        eprintln!("Could not drop the pending mserve.json settings after a repair: {err}");
    }

    Ok(SyncMserveJsonResult {
        status: "synced".to_string(),
        message: "mserve.json was rebuilt successfully.".to_string(),
        config: Some(config),
        updated: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn repair_payload(directory: &Path, id: Option<&str>) -> RepairMserveJsonPayload {
        RepairMserveJsonPayload {
            id: id.map(str::to_string),
            directory: directory.to_string_lossy().to_string(),
            file: "server.jar".to_string(),
            ram: 2.0,
            ram_mode: None,
            storage_limit: 10,
            auto_backup: Vec::new(),
            auto_backup_interval: 60,
            auto_restart: false,
            sleep_enabled: None,
            sleep_idle_minutes: None,
            sleep_motd: None,
            custom_flags: Vec::new(),
            java_installation: None,
            provider: None,
            telemetry_host: None,
            telemetry_port: None,
        }
    }

    fn written_id(directory: &Path) -> String {
        let raw = fs::read_to_string(directory.join("mserve.json")).unwrap();
        let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
        value["id"].as_str().unwrap().to_string()
    }

    #[test]
    fn repair_keeps_the_supplied_id_when_mserve_json_is_corrupt() {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("mserve.json"),
            r#"{ "id": "original-id", broken"#,
        )
        .unwrap();

        let result =
            repair_server_mserve_json(repair_payload(root.path(), Some("original-id"))).unwrap();
        assert_eq!(result.config.unwrap().id, "original-id");
        assert_eq!(written_id(root.path()), "original-id");
    }

    #[test]
    fn repair_drops_the_mserve_json_values_staged_against_the_old_file() {
        use crate::app::support::{read_pending_settings, update_pending_settings};
        let root = tempfile::tempdir().unwrap();
        update_pending_settings(root.path(), |pending| {
            pending
                .mserve
                .insert("ram".to_string(), serde_json::json!(8.0));
            pending
                .properties
                .insert("motd".to_string(), "Hi".to_string());
            Ok(())
        })
        .unwrap();

        repair_server_mserve_json(repair_payload(root.path(), Some("original-id"))).unwrap();
        let pending = read_pending_settings(root.path()).unwrap();
        assert!(pending.mserve.is_empty());
        assert_eq!(pending.properties.len(), 1);
    }

    #[test]
    fn repair_keeps_the_supplied_id_when_mserve_json_is_missing() {
        let root = tempfile::tempdir().unwrap();

        let result =
            repair_server_mserve_json(repair_payload(root.path(), Some("original-id"))).unwrap();
        assert_eq!(result.config.unwrap().id, "original-id");
    }

    #[test]
    fn repair_without_a_supplied_id_keeps_the_readable_existing_id() {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("mserve.json"),
            r#"{ "id": "on-disk-id", "file": "server.jar" }"#,
        )
        .unwrap();

        let result = repair_server_mserve_json(repair_payload(root.path(), None)).unwrap();
        assert_eq!(result.config.unwrap().id, "on-disk-id");
    }

    #[test]
    fn sync_writes_the_supplied_id_over_a_different_one_only_once() {
        let root = tempfile::tempdir().unwrap();
        repair_server_mserve_json(repair_payload(root.path(), Some("copied-id"))).unwrap();
        let directory = root.path().to_string_lossy().to_string();
        let sync = || {
            let result =
                sync_server_mserve_json(directory.clone(), Some("stored-id".to_string())).unwrap();
            (result.config.unwrap().id, result.updated)
        };

        assert_eq!(sync(), ("stored-id".to_string(), true));
        assert_eq!(written_id(root.path()), "stored-id");
        assert_eq!(sync(), ("stored-id".to_string(), false));
    }

    #[test]
    fn sync_without_a_supplied_id_keeps_the_one_on_disk() {
        let root = tempfile::tempdir().unwrap();
        repair_server_mserve_json(repair_payload(root.path(), Some("on-disk-id"))).unwrap();

        let directory = root.path().to_string_lossy().to_string();
        let result = sync_server_mserve_json(directory, None).unwrap();
        assert_eq!(result.config.unwrap().id, "on-disk-id");
        assert!(!result.updated);
        assert_eq!(written_id(root.path()), "on-disk-id");
    }
}
