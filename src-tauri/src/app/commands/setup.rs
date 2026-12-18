use super::super::support::{
    DEFAULT_SLEEP_IDLE_MINUTES, DEFAULT_SLEEP_MOTD, RAM_MODE_AUTO, copy_jar_to_server_directory,
    default_backup_policy, default_backup_scope, default_provider_for_file, default_synced_config,
    default_telemetry_host, default_telemetry_port, ensure_default_motd, find_first_jar_file_name,
    generate_server_id, has_required_mserve_json_fields, normalize_auto_backup_modes,
    normalize_custom_flags, normalize_provider, normalize_ram_mode, parse_mserve_top_level_object,
    resolve_repair_file, sanitize_mserve_value_config, synced_mserve_json_string, write_eula,
    write_synced_mserve_json,
};
use super::super::{
    InitServerPayload, InitServerResult, RepairMserveJsonPayload, SyncMserveJsonResult,
    SyncedMserveConfig,
};
use std::fs;
use std::path::{Path, PathBuf};

/// Clamps an optional idle-minutes value from a payload to at least 1, defaulting
/// when absent. Keeps sleep-mode plumbing consistent across create and repair.
fn resolve_sleep_idle_minutes(minutes: Option<u32>) -> u32 {
    minutes.unwrap_or(DEFAULT_SLEEP_IDLE_MINUTES).max(1)
}

/// Resolves an optional MOTD from a payload, falling back to the default when blank.
/// Whitespace is preserved verbatim: leading spaces are how the MOTD editor centers
/// and right-aligns a line.
fn resolve_sleep_motd(motd: Option<&str>) -> String {
    motd.filter(|value| !value.trim().is_empty())
        .map_or_else(|| DEFAULT_SLEEP_MOTD.to_string(), str::to_string)
}

/// Proxies (Velocity, BungeeCord, Waterfall) don't read `server.properties`.
fn is_proxy_provider_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "velocity" | "bungeecord" | "waterfall"
    )
}

/// The existing mserve.json, normalized, when it parses as a JSON object. Unknown
/// keys and missing fields are tolerated (they fall back to defaults).
fn read_existing_config(directory: &Path) -> Option<SyncedMserveConfig> {
    let raw = fs::read_to_string(directory.join("mserve.json")).ok()?;
    let object = parse_mserve_top_level_object(&raw).ok()?;
    Some(sanitize_mserve_value_config(directory, &object))
}

#[tauri::command]
pub(in crate::app) fn initialize_server(
    payload: InitServerPayload,
) -> Result<InitServerResult, String> {
    let directory_str = payload.directory.trim();
    if directory_str.is_empty() {
        return Ok(InitServerResult {
            ok: false,
            message: "Server directory is required.".to_string(),
            id: String::new(),
            file: payload.file,
            directory: payload.directory,
        });
    }

    let directory = PathBuf::from(directory_str);

    if !directory.exists() {
        if !payload.create_directory_if_missing {
            return Ok(InitServerResult {
                ok: false,
                message: "Directory does not exist. Enable 'Create directory if it doesn't exist' or choose another path.".to_string(),
                id: String::new(),
                file: payload.file,
                directory: directory_str.to_string(),
            });
        }

        fs::create_dir_all(&directory).map_err(|err| err.to_string())?;
    }

    let conflicting = if payload.adopt_existing_directory {
        // Adopted directories were just populated by a modpack or loader
        // install; only an existing mserve.json means another managed server lives here.
        directory.join("mserve.json").exists()
    } else {
        directory.join("mserve.json").exists() || directory.join("server.properties").exists()
    };
    if conflicting {
        return Ok(InitServerResult {
            ok: false,
            message: "There is already a server in this location.".to_string(),
            id: String::new(),
            file: payload.file,
            directory: directory_str.to_string(),
        });
    }

    let auto_backup = normalize_auto_backup_modes(payload.auto_backup);

    // Copy the jar file to the server directory. Adopted directories already
    // hold their launch file (or use an argfile launch), so the name is taken
    // as-is.
    let (resolved_file, copy_message) = if payload.adopt_existing_directory {
        (
            payload.file.trim().to_string(),
            "Adopted existing server files.".to_string(),
        )
    } else {
        copy_jar_to_server_directory(&directory, payload.file.trim())?
    };
    let server_id = generate_server_id();
    let provider = payload.provider.as_ref().map_or_else(
        || default_provider_for_file(&resolved_file),
        |value| normalize_provider(value, &resolved_file),
    );

    let config = SyncedMserveConfig {
        id: server_id.clone(),
        file: resolved_file.clone(),
        ram: payload.ram.max(0.25),
        ram_mode: normalize_ram_mode(payload.ram_mode.as_deref(), RAM_MODE_AUTO),
        storage_limit: payload.storage_limit.max(1),
        auto_backup,
        auto_backup_interval: payload.auto_backup_interval.max(1),
        backup_policy: default_backup_policy(),
        backup_max_count: 0,
        backup_max_age_days: 0,
        backup_scope: default_backup_scope(),
        auto_restart: payload.auto_restart,
        sleep_enabled: payload.sleep_enabled,
        sleep_idle_minutes: resolve_sleep_idle_minutes(payload.sleep_idle_minutes),
        sleep_motd: resolve_sleep_motd(payload.sleep_motd.as_deref()),
        custom_flags: normalize_custom_flags(payload.custom_flags.unwrap_or_default()),
        java_installation: payload
            .java_installation
            .as_deref()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty()),
        telemetry_host: default_telemetry_host(),
        telemetry_port: default_telemetry_port(&directory, &provider.name),
        provider,
        created_at: chrono::Local::now().to_rfc3339(),
        tunnel_enabled: false,
        tunnel_id: None,
        tunnel_address: None,
        upnp_enabled: false,
        rcon_enabled: true,
    };

    write_synced_mserve_json(&directory, &config)?;

    if payload.auto_agree_eula {
        write_eula(&directory)?;
    }

    // A new server shows its own name in the multiplayer list rather than "A
    // Minecraft Server". Best-effort: a missing MOTD must never fail a create.
    // Proxies keep their MOTD in their own config file (velocity.toml…).
    if !is_proxy_provider_name(&config.provider.name)
        && let Some(name) = directory.file_name().and_then(|name| name.to_str())
    {
        let _ = ensure_default_motd(&directory, name);
    }

    Ok(InitServerResult {
        ok: true,
        message: format!("Initialization complete. {copy_message}"),
        id: server_id,
        file: resolved_file,
        directory: directory_str.to_string(),
    })
}

#[tauri::command]
pub(in crate::app) fn import_server(directory: String) -> Result<InitServerResult, String> {
    let directory_str = directory.trim();
    if directory_str.is_empty() {
        return Ok(InitServerResult {
            ok: false,
            message: "Server directory is required.".to_string(),
            id: String::new(),
            file: String::new(),
            directory: directory.clone(),
        });
    }

    let directory_path = PathBuf::from(directory_str);

    if !directory_path.exists() {
        return Ok(InitServerResult {
            ok: false,
            message: "Directory does not exist.".to_string(),
            id: String::new(),
            file: String::new(),
            directory: directory_str.to_string(),
        });
    }

    if !directory_path.is_dir() {
        return Ok(InitServerResult {
            ok: false,
            message: "Path is not a directory.".to_string(),
            id: String::new(),
            file: String::new(),
            directory: directory_str.to_string(),
        });
    }

    let (server_id, jar_file, message) = if let Some(existing) =
        read_existing_config(&directory_path)
    {
        (
            existing.id,
            existing.file,
            "Server already has mserve.json configuration. It will be validated and synced on import.".to_string(),
        )
    } else if directory_path.join("mserve.json").exists() {
        // Present but unreadable: the sync step that follows import sends it
        // through the repair dialog.
        (
            generate_server_id(),
            find_first_jar_file_name(&directory_path).unwrap_or_default(),
            "Server already has mserve.json configuration. It will be validated and synced on import.".to_string(),
        )
    } else {
        let Some(found_jar) = find_first_jar_file_name(&directory_path) else {
            return Ok(InitServerResult {
                ok: false,
                message:
                    "No jar file found in server directory. Please add a server.jar file first."
                        .to_string(),
                id: String::new(),
                file: String::new(),
                directory: directory_str.to_string(),
            });
        };

        // The defaults already target the first jar in the directory.
        let config = default_synced_config(&directory_path);
        write_synced_mserve_json(&directory_path, &config)?;

        (
            config.id,
            found_jar.clone(),
            format!("Created mserve.json with default settings. Found jar file: {found_jar}"),
        )
    };

    Ok(InitServerResult {
        ok: true,
        message,
        id: server_id,
        file: jar_file,
        directory: directory_str.to_string(),
    })
}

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
    };

    write_synced_mserve_json(&directory_path, &config)?;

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

    fn adopt_payload(directory: &Path, file: &str) -> InitServerPayload {
        InitServerPayload {
            directory: directory.to_string_lossy().to_string(),
            create_directory_if_missing: false,
            adopt_existing_directory: true,
            file: file.to_string(),
            ram: 2.0,
            ram_mode: None,
            storage_limit: 10,
            auto_restart: false,
            sleep_enabled: false,
            sleep_idle_minutes: None,
            sleep_motd: None,
            auto_backup: Vec::new(),
            auto_backup_interval: 60,
            auto_agree_eula: false,
            java_installation: None,
            custom_flags: None,
            provider: None,
        }
    }

    #[test]
    fn init_writes_the_server_name_as_the_default_motd() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("Survival World");
        fs::create_dir(&directory).unwrap();

        let result = initialize_server(adopt_payload(&directory, "paper-1.21.4-100.jar")).unwrap();
        assert!(result.ok, "{}", result.message);
        assert_eq!(
            fs::read_to_string(directory.join("server.properties")).unwrap(),
            "motd=Survival World\n"
        );
    }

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

    #[test]
    fn init_leaves_proxies_without_server_properties() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("Proxy");
        fs::create_dir(&directory).unwrap();

        let result = initialize_server(adopt_payload(&directory, "velocity-3.4.0.jar")).unwrap();
        assert!(result.ok, "{}", result.message);
        assert!(!directory.join("server.properties").exists());
    }
}
