mod copy;
mod sync;

use super::super::support::{
    DEFAULT_SLEEP_IDLE_MINUTES, DEFAULT_SLEEP_MOTD, RAM_MODE_AUTO,
    WHITELIST_JOIN_PROMPT_UNTIL_HANDLED, copy_jar_to_server_directory, default_backup_policy,
    default_backup_scope, default_provider_for_file, default_synced_config, default_telemetry_host,
    default_telemetry_port, ensure_default_motd, find_first_jar_file_name, generate_server_id,
    mark_assumed_proxy_port, normalize_auto_backup_modes, normalize_custom_flags,
    normalize_hosting_choice, normalize_provider, normalize_ram_mode,
    parse_mserve_top_level_object, sanitize_mserve_value_config, write_eula,
    write_synced_mserve_json,
};
use super::super::{InitServerPayload, InitServerResult, ListedServer, SyncedMserveConfig};
use copy::{is_copy_of_listed_server, separate_copy};
use std::fs;
use std::path::{Path, PathBuf};

pub(in crate::app) use sync::*;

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
            telemetry_port: None,
            notice: None,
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
                telemetry_port: None,
                notice: None,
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
            telemetry_port: None,
            notice: None,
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
        hosting_choice: normalize_hosting_choice(payload.hosting_choice.as_deref()),
        whitelist_join_prompt: WHITELIST_JOIN_PROMPT_UNTIL_HANDLED.to_string(),
    };

    write_synced_mserve_json(&directory, &config)?;
    mark_assumed_proxy_port(&directory, &config.provider.name)?;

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
        telemetry_port: Some(config.telemetry_port),
        notice: None,
    })
}

#[tauri::command]
pub(in crate::app) fn import_server(
    directory: String,
    listed: Vec<ListedServer>,
) -> Result<InitServerResult, String> {
    let directory_str = directory.trim();
    if directory_str.is_empty() {
        return Ok(InitServerResult {
            ok: false,
            message: "Server directory is required.".to_string(),
            id: String::new(),
            file: String::new(),
            directory: directory.clone(),
            telemetry_port: None,
            notice: None,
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
            telemetry_port: None,
            notice: None,
        });
    }

    if !directory_path.is_dir() {
        return Ok(InitServerResult {
            ok: false,
            message: "Path is not a directory.".to_string(),
            id: String::new(),
            file: String::new(),
            directory: directory_str.to_string(),
            telemetry_port: None,
            notice: None,
        });
    }

    let mut notice = None;
    let (server_id, jar_file, message) = if let Some(existing) =
        read_existing_config(&directory_path)
    {
        let id = if is_copy_of_listed_server(&listed, &existing.id, &directory_path) {
            let (id, note) = separate_copy(&directory_path, &existing)?;
            notice = note;
            id
        } else {
            existing.id
        };
        (
            id,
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
                telemetry_port: None,
                notice: None,
            });
        };

        // The defaults already target the first jar in the directory.
        let config = default_synced_config(&directory_path);
        write_synced_mserve_json(&directory_path, &config)?;
        mark_assumed_proxy_port(&directory_path, &config.provider.name)?;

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
        telemetry_port: None,
        notice,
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
            hosting_choice: None,
        }
    }

    #[test]
    fn init_stores_the_hosting_choice() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("Friends");
        fs::create_dir(&directory).unwrap();

        let mut payload = adopt_payload(&directory, "paper-1.21.4-100.jar");
        payload.hosting_choice = Some("port-forward".to_string());
        assert!(initialize_server(payload).unwrap().ok);

        let written: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(directory.join("mserve.json")).unwrap())
                .unwrap();
        assert_eq!(written["hosting_choice"], "port-forward");
        let config = crate::app::support::get_runtime_config(&directory).unwrap();
        assert_eq!(config.hosting_choice.as_deref(), Some("port-forward"));
    }

    #[test]
    fn init_drops_an_unknown_hosting_choice() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("Odd");
        fs::create_dir(&directory).unwrap();

        let mut payload = adopt_payload(&directory, "paper-1.21.4-100.jar");
        payload.hosting_choice = Some("carrier-pigeon".to_string());
        assert!(initialize_server(payload).unwrap().ok);

        let config = crate::app::support::get_runtime_config(&directory).unwrap();
        assert_eq!(config.hosting_choice, None);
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

    #[test]
    fn init_returns_the_port_it_saved() {
        // BUG-082: the app assumed 25565 while mserve.json said 25577.
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("Bungee");
        fs::create_dir(&directory).unwrap();

        let result = initialize_server(adopt_payload(&directory, "BungeeCord.jar")).unwrap();
        assert!(result.ok, "{}", result.message);
        let config = crate::app::support::get_runtime_config(&directory).unwrap();
        assert_eq!(result.telemetry_port, Some(25577));
        assert_eq!(config.telemetry_port, Some(25577));
    }

    fn listed(id: &str, directory: &Path) -> Vec<ListedServer> {
        vec![ListedServer {
            id: id.to_string(),
            directory: directory.to_string_lossy().to_string(),
        }]
    }

    fn import(directory: &Path, listed: Vec<ListedServer>) -> InitServerResult {
        import_server(directory.to_string_lossy().to_string(), listed).unwrap()
    }

    fn mserve_json(directory: &Path) -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(directory.join("mserve.json")).unwrap()).unwrap()
    }

    #[test]
    fn importing_a_copied_folder_gives_it_its_own_identity() {
        // BUG-081: the copy kept the original's id, so the app dropped it.
        let root = tempfile::tempdir().unwrap();
        let original = root.path().join("Survival");
        let copy = root.path().join("Survival - Copy");
        fs::create_dir(&original).unwrap();
        fs::create_dir(&copy).unwrap();
        let original_id = initialize_server(adopt_payload(&original, "paper-1.21.4-100.jar"))
            .unwrap()
            .id;
        crate::app::support::patch_mserve_json(
            &original,
            &[
                ("tunnel_enabled", serde_json::json!(true)),
                ("tunnel_id", serde_json::json!("tunnel-1")),
                ("tunnel_address", serde_json::json!("a.joinmc.link")),
                ("hosting_choice", serde_json::json!("tunnel")),
            ],
        )
        .unwrap();
        fs::write(
            original.join("server.properties"),
            "rcon.port=25575\nrcon.password=shared\n",
        )
        .unwrap();
        for file in ["mserve.json", "server.properties"] {
            fs::copy(original.join(file), copy.join(file)).unwrap();
        }
        let original_json = fs::read(original.join("mserve.json")).unwrap();

        let result = import(&copy, listed(&original_id, &original));

        assert!(result.ok, "{}", result.message);
        assert_ne!(result.id, original_id);
        assert!(result.notice.is_some());
        let written = mserve_json(&copy);
        assert_eq!(written["id"], result.id.as_str());
        assert_eq!(written["tunnel_enabled"], false);
        assert!(written["tunnel_id"].is_null());
        assert!(written["tunnel_address"].is_null());
        assert_eq!(written["hosting_choice"], "local");
        let properties = fs::read_to_string(copy.join("server.properties")).unwrap();
        assert!(!properties.contains("rcon.password=shared"), "{properties}");
        assert_eq!(
            fs::read(original.join("mserve.json")).unwrap(),
            original_json
        );
        assert_eq!(
            fs::read_to_string(original.join("server.properties")).unwrap(),
            "rcon.port=25575\nrcon.password=shared\n"
        );
    }

    #[test]
    fn importing_a_moved_or_removed_server_keeps_its_id() {
        // BUG-081: only a copy gets a new id.
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("Survival");
        fs::create_dir(&directory).unwrap();
        let id = initialize_server(adopt_payload(&directory, "paper-1.21.4-100.jar"))
            .unwrap()
            .id;
        let before = fs::read(directory.join("mserve.json")).unwrap();

        for listed in [
            // Removed from the app, then added again.
            Vec::new(),
            // Moved: the folder it was listed at is gone.
            listed(&id, &root.path().join("Old place")),
            // The same folder, spelled another way.
            listed(&id, &directory.join(".")),
            listed("srv-other", root.path()),
        ] {
            let result = import(&directory, listed);
            assert_eq!(result.id, id);
            assert_eq!(result.notice, None);
        }
        assert_eq!(fs::read(directory.join("mserve.json")).unwrap(), before);
    }

    #[test]
    fn a_new_velocity_proxy_follows_the_port_it_generates() {
        // BUG-084: older versions generate 25577, mserve had assumed 25565.
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("Proxy");
        fs::create_dir(&directory).unwrap();
        initialize_server(adopt_payload(&directory, "velocity-3.3.0.jar")).unwrap();
        // The app syncs mserve.json at launch, which keeps the mark.
        sync_server_mserve_json(directory.to_string_lossy().to_string(), None).unwrap();

        fs::write(
            directory.join("velocity.toml"),
            "bind = \"0.0.0.0:25577\"\n",
        )
        .unwrap();

        assert_eq!(
            crate::app::support::follow_generated_proxy_port(&directory),
            Some(25577)
        );
        assert_eq!(mserve_json(&directory)["telemetry_port"], 25577);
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
