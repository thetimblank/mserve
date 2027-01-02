mod pending;
mod seamless_wake;

use super::super::support::{
    DEFAULT_SLEEP_MOTD, copy_pending_jar, disable_rcon, home_dir, is_rcon_managed,
    move_directory_with_fallback, normalize_auto_backup_modes, normalize_backup_policy,
    normalize_backup_scope, normalize_custom_flags, normalize_provider, normalize_ram_mode,
    parse_mserve_top_level_object, parse_whitelist_join_prompt, patch_mserve_json,
    sanitize_mserve_value_config, server_key, swap_files, synced_mserve_json_value,
    update_pending_settings, write_synced_mserve_json,
};
use super::super::{
    LifecycleState, RuntimeState, SyncedMserveConfig, UpdateServerSettingsPayload,
    UpdateServerSettingsResult,
};
use super::run_blocking;
use super::runtime::{emit_offline, release_sleeping};
use serde_json::{Map, Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tauri::State;

pub(in crate::app) use pending::*;
pub(in crate::app) use seamless_wake::*;

/// The mserve.json keys the settings form stages while a JVM runs: the ones a
/// run reads at launch. The backup and sleep fields aren't among them: their
/// own sections save them live, and a running server picks them up.
const STAGED_FORM_KEYS: [&str; 8] = [
    "ram",
    "ram_mode",
    "auto_restart",
    "custom_flags",
    "java_installation",
    "provider",
    "telemetry_host",
    "telemetry_port",
];

#[tauri::command]
pub(in crate::app) fn get_default_servers_root_path() -> Result<String, String> {
    Ok(home_dir()
        .join("mserve")
        .join("servers")
        .to_string_lossy()
        .to_string())
}

/// Resolves a server directory that already has an mserve.json.
pub(super) fn managed_server_directory(directory: &str) -> Result<PathBuf, String> {
    let directory_path = PathBuf::from(directory.trim());
    if !directory_path.exists() || !directory_path.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }
    if !directory_path.join("mserve.json").exists() {
        return Err("mserve.json not found in server directory.".to_string());
    }
    Ok(directory_path)
}

/// Updates only the backup-related fields in mserve.json (`storage_limit`,
/// `auto_backup`, `auto_backup_interval`, retention policy and scope). Does not
/// require the server to be offline so these settings can be changed while the
/// server is running. The retention fields are optional so callers can update
/// triggers without touching policy (and vice versa).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(in crate::app) fn update_server_backup_settings(
    directory: String,
    storage_limit: u32,
    auto_backup: Vec<String>,
    auto_backup_interval: u32,
    backup_policy: Option<String>,
    backup_max_count: Option<u32>,
    backup_max_age_days: Option<u32>,
    backup_scope: Option<Vec<String>>,
) -> Result<(), String> {
    let directory_path = managed_server_directory(&directory)?;

    let mut updates: Vec<(&str, Value)> = vec![
        ("storage_limit", json!(storage_limit.max(1))),
        (
            "auto_backup",
            json!(normalize_auto_backup_modes(auto_backup)),
        ),
        ("auto_backup_interval", json!(auto_backup_interval.max(1))),
    ];
    if let Some(policy) = backup_policy {
        updates.push((
            "backup_policy",
            json!(normalize_backup_policy(Some(&policy))),
        ));
    }
    if let Some(max_count) = backup_max_count {
        updates.push(("backup_max_count", json!(max_count)));
    }
    if let Some(max_age_days) = backup_max_age_days {
        updates.push(("backup_max_age_days", json!(max_age_days)));
    }
    if let Some(scope) = backup_scope {
        updates.push(("backup_scope", json!(normalize_backup_scope(Some(&scope)))));
    }

    patch_mserve_json(&directory_path, &updates)
}

/// Persists just the per-server Java pin in mserve.json without touching any
/// other settings. Used by the automatic start-failure fallback to remember the
/// Java version that actually worked, and to clear the pin back to automatic.
#[tauri::command]
pub(in crate::app) fn set_server_java_installation(
    directory: String,
    java_installation: Option<String>,
) -> Result<(), String> {
    let directory_path = managed_server_directory(&directory)?;
    let java_installation = java_installation
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    patch_mserve_json(
        &directory_path,
        &[("java_installation", json!(java_installation))],
    )
}

/// Persists just the per-server extra Java flags in mserve.json without touching
/// any other settings. Used by the automatic start-failure fallback to fix a
/// `--nogui` that the server's jar rejects.
#[tauri::command]
pub(in crate::app) fn set_server_custom_flags(
    directory: String,
    custom_flags: Vec<String>,
) -> Result<(), String> {
    let directory_path = managed_server_directory(&directory)?;
    patch_mserve_json(
        &directory_path,
        &[("custom_flags", json!(normalize_custom_flags(custom_flags)))],
    )
}

/// Saves just the sleep settings (`sleep_enabled`, `sleep_idle_minutes`,
/// `sleep_motd`) to mserve.json, also while the server runs. The supervisor
/// re-reads them on every poll and the wake listener when sleep starts, so a
/// running server picks them up without a restart. A blank MOTD goes back to
/// the default one.
#[tauri::command]
pub(in crate::app) fn set_server_sleep_settings(
    directory: String,
    sleep_enabled: bool,
    sleep_idle_minutes: u32,
    sleep_motd: String,
) -> Result<(), String> {
    let directory_path = managed_server_directory(&directory)?;
    patch_mserve_json(
        &directory_path,
        &sleep_settings_updates(sleep_enabled, sleep_idle_minutes, &sleep_motd),
    )
}

/// Saves just mserve.json `whitelist_join_prompt` ("until-handled", "auto-hide"
/// or "off"), also while the server runs. Only the frontend's players panel
/// reads it, so it applies at once and is never staged in .mserve-pending.json.
#[tauri::command]
pub(in crate::app) fn set_server_whitelist_join_prompt(
    directory: String,
    mode: String,
) -> Result<(), String> {
    let directory_path = managed_server_directory(&directory)?;
    let mode = parse_whitelist_join_prompt(&mode)?;
    patch_mserve_json(&directory_path, &[("whitelist_join_prompt", json!(mode))])
}

fn sleep_settings_updates(
    sleep_enabled: bool,
    sleep_idle_minutes: u32,
    sleep_motd: &str,
) -> [(&'static str, Value); 3] {
    // Kept verbatim otherwise: leading spaces are the MOTD editor's alignment padding.
    let motd = if sleep_motd.trim().is_empty() {
        DEFAULT_SLEEP_MOTD
    } else {
        sleep_motd
    };
    [
        ("sleep_enabled", json!(sleep_enabled)),
        ("sleep_idle_minutes", json!(sleep_idle_minutes.max(1))),
        ("sleep_motd", json!(motd)),
    ]
}

/// Turns mserve's use of RCON on or off for a server (mserve.json
/// `rcon_enabled`). Off also turns RCON off in server.properties, then leaves
/// the RCON keys to the user; on lets the next start provision it again. While
/// a JVM runs the change is staged: a live run keeps the RCON link it started with.
#[tauri::command]
pub(in crate::app) fn set_server_rcon(
    directory: String,
    enabled: bool,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<SettingsSaveOutcome, String> {
    let directory_path = managed_server_directory(&directory)?;
    {
        let mut processes = state.processes.lock().map_err(|_| "Runtime lock failed.")?;
        let mut runtime = processes.get_mut(&server_key(&directory));
        if runtime.as_mut().is_some_and(|runtime| jvm_running(runtime)) {
            drop(processes);
            stage_server_rcon(&directory_path, enabled)?;
            return Ok(SettingsSaveOutcome { staged: true });
        }
        // A sleeping server's run already closed its session; this makes sure
        // nothing tracked keeps an RCON link the user just turned off.
        if !enabled && let Some(session) = runtime.and_then(|runtime| runtime.rcon.take()) {
            session.close();
        }
    }
    apply_pending_before_save(Some(&app), &directory);
    set_server_rcon_blocking(&directory_path, enabled)?;
    Ok(SettingsSaveOutcome { staged: false })
}

fn stage_server_rcon(directory: &Path, enabled: bool) -> Result<(), String> {
    let mut saved = serde_json::Map::new();
    saved.insert(
        "rcon_enabled".to_string(),
        json!(is_rcon_managed(directory)),
    );
    update_pending_settings(directory, |pending| {
        pending.stage_mserve(&saved, [("rcon_enabled".to_string(), json!(enabled))]);
        Ok(())
    })
    .map(|_| ())
}

fn set_server_rcon_blocking(directory: &Path, enabled: bool) -> Result<(), String> {
    // server.properties first: if it can't be written, mserve.json still says
    // RCON is managed, which matches the file.
    if !enabled {
        disable_rcon(directory)?;
    }
    patch_mserve_json(directory, &[("rcon_enabled", json!(enabled))])
}

/// Whether mserve manages RCON for a server (for the settings toggle and the
/// server.properties editor), counting a change pending for the next start.
#[tauri::command]
pub(in crate::app) fn get_server_rcon(directory: String) -> Result<bool, String> {
    Ok(rcon_managed_after_pending(Path::new(directory.trim())))
}

/// Saves the settings form. While the server's JVM runs, the changes are
/// staged for its next start instead (the result says `staged`); renaming or
/// moving the server still needs it stopped.
#[tauri::command]
pub(in crate::app) async fn update_server_settings(
    app: tauri::AppHandle,
    payload: UpdateServerSettingsPayload,
    state: State<'_, RuntimeState>,
) -> Result<UpdateServerSettingsResult, String> {
    let current_directory = payload.directory.trim().to_string();
    if current_directory.is_empty() {
        return Err("Server directory is required.".to_string());
    }

    let key = server_key(&current_directory);
    let (sleeping_generation, running) = {
        let mut processes = state.processes.lock().map_err(|_| "Runtime lock failed.")?;
        match processes.get_mut(&key) {
            Some(existing) => {
                if jvm_running(existing) {
                    (None, true)
                } else if existing.state == LifecycleState::Sleeping {
                    // Torn down only once the update succeeds (below), so a
                    // failed edit leaves the server asleep and wakeable.
                    (Some(existing.generation), false)
                } else {
                    processes.remove(&key);
                    (None, false)
                }
            }
            None => (None, false),
        }
    };

    let directory = current_directory.clone();
    if running {
        return run_blocking(move || stage_server_settings_blocking(&directory, &payload)).await;
    }
    let blocking_app = app.clone();
    let result = run_blocking(move || {
        apply_pending_before_save(Some(&blocking_app), &directory);
        update_server_settings_blocking(&directory, payload)
    })
    .await?;

    // A sleeping server's wake listener (and tunnel) would keep the port and
    // wake the old configuration, so shut them down now that it's changed.
    if let Some(generation) = sleeping_generation {
        let released = {
            let mut processes = state.processes.lock().map_err(|_| "Runtime lock failed.")?;
            match processes.get_mut(&key) {
                Some(existing)
                    if existing.generation == generation
                        && existing.state == LifecycleState::Sleeping =>
                {
                    let event = release_sleeping(existing);
                    processes.remove(&key);
                    Some(event)
                }
                _ => None,
            }
        };
        if let Some(event) = released {
            emit_offline(&app, event);
        }
    }

    Ok(result)
}

/// mserve.json in `directory`, as mserve reads and normalizes it.
fn read_saved_config(directory: &Path) -> Result<(SyncedMserveConfig, Map<String, Value>), String> {
    if !directory.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }
    let mserve_path = directory.join("mserve.json");
    if !mserve_path.exists() {
        return Err("mserve.json not found in server directory.".to_string());
    }
    let config_text = fs::read_to_string(&mserve_path).map_err(|err| err.to_string())?;
    let object = parse_mserve_top_level_object(&config_text)
        .map_err(|_| "Invalid mserve.json format.".to_string())?;
    let config = sanitize_mserve_value_config(directory, &object);
    if config.file.trim().is_empty() {
        return Err("Invalid server jar file in mserve.json.".to_string());
    }
    Ok((config, object))
}

/// The form fields a launch reads ([`STAGED_FORM_KEYS`]).
fn apply_launch_settings(config: &mut SyncedMserveConfig, payload: &UpdateServerSettingsPayload) {
    config.ram = payload.ram.max(0.25);
    if let Some(mode) = payload.ram_mode.as_deref() {
        config.ram_mode = normalize_ram_mode(Some(mode), &config.ram_mode);
    }
    config.auto_restart = payload.auto_restart;
    config.custom_flags = normalize_custom_flags(payload.custom_flags.clone());
    config.java_installation = payload
        .java_installation
        .as_deref()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    config.provider = normalize_provider(&payload.provider, &config.file);
    config.telemetry_host = payload
        .telemetry_host
        .as_deref()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| config.telemetry_host.clone());
    config.telemetry_port = payload
        .telemetry_port
        .filter(|value| *value > 0)
        .unwrap_or(config.telemetry_port);
}

/// The backup and sleep fields, which also save live through their own commands.
fn apply_live_settings(config: &mut SyncedMserveConfig, payload: &UpdateServerSettingsPayload) {
    config.auto_backup = normalize_auto_backup_modes(payload.auto_backup.clone());
    config.storage_limit = payload.storage_limit.max(1);
    config.auto_backup_interval = payload.auto_backup_interval.max(1);
    config.sleep_enabled = payload.sleep_enabled;
    config.sleep_idle_minutes = payload
        .sleep_idle_minutes
        .unwrap_or(config.sleep_idle_minutes)
        .max(1);
    // Kept verbatim — leading spaces are the MOTD editor's alignment padding.
    if let Some(motd) = payload
        .sleep_motd
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        config.sleep_motd = motd.to_string();
    }
    if let Some(policy) = payload.backup_policy.as_deref() {
        config.backup_policy = normalize_backup_policy(Some(policy));
    }
    if let Some(max_count) = payload.backup_max_count {
        config.backup_max_count = max_count;
    }
    if let Some(max_age_days) = payload.backup_max_age_days {
        config.backup_max_age_days = max_age_days;
    }
    if let Some(scope) = payload.backup_scope.as_deref() {
        config.backup_scope = normalize_backup_scope(Some(scope));
    }
}

/// The jar chosen to swap in, when the form has one.
fn jar_swap_source(payload: &UpdateServerSettingsPayload) -> Result<Option<PathBuf>, String> {
    let Some(swap_path) = payload
        .jar_swap_path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
    else {
        return Ok(None);
    };
    if !swap_path.to_lowercase().ends_with(".jar") {
        return Err("Selected file must be a .jar file.".to_string());
    }
    Ok(Some(PathBuf::from(swap_path)))
}

/// The settings form while the server's JVM runs: stages what differs from the
/// saved mserve.json (and the new jar, copied into the server folder) for the
/// next start. Refuses a rename or move, which needs the server stopped.
fn stage_server_settings_blocking(
    current_directory: &str,
    payload: &UpdateServerSettingsPayload,
) -> Result<UpdateServerSettingsResult, String> {
    let directory_path = PathBuf::from(current_directory);
    let renamed = payload
        .new_directory
        .as_deref()
        .map(str::trim)
        .is_some_and(|target| !target.is_empty() && Path::new(target) != directory_path);
    if renamed {
        return Err("Stop the server before renaming or moving it.".to_string());
    }
    let (saved, _) = read_saved_config(&directory_path)?;
    let jar_source = jar_swap_source(payload)?;

    let mut next = saved.clone();
    apply_launch_settings(&mut next, payload);
    let saved_value = synced_mserve_json_value(&saved);
    let next_value = synced_mserve_json_value(&next);
    let saved_object = saved_value.as_object().cloned().unwrap_or_default();
    let staged = STAGED_FORM_KEYS.iter().map(|key| {
        (
            (*key).to_string(),
            next_value.get(*key).cloned().unwrap_or(Value::Null),
        )
    });
    update_pending_settings(&directory_path, |pending| {
        pending.stage_mserve(&saved_object, staged);
        if let Some(source) = &jar_source {
            pending.jar = Some(copy_pending_jar(&directory_path, source)?);
        }
        Ok(())
    })?;

    Ok(UpdateServerSettingsResult {
        directory: current_directory.to_string(),
        file: saved.file,
        provider: saved.provider,
        telemetry_host: saved.telemetry_host,
        telemetry_port: saved.telemetry_port,
        staged: true,
    })
}

fn update_server_settings_blocking(
    current_directory: &str,
    payload: UpdateServerSettingsPayload,
) -> Result<UpdateServerSettingsResult, String> {
    let mut directory_path = PathBuf::from(current_directory);
    let (mut config, _) = read_saved_config(&directory_path)?;

    if let Some(selected_jar) = jar_swap_source(&payload)? {
        let current_jar = directory_path.join(&config.file);
        swap_files(&current_jar, &selected_jar)?;
    }

    if let Some(new_directory_raw) = payload.new_directory.as_deref() {
        let target_trimmed = new_directory_raw.trim();
        if !target_trimmed.is_empty() {
            let target_directory = PathBuf::from(target_trimmed);
            if directory_path != target_directory {
                if target_directory.exists() {
                    return Err("Target server directory already exists.".to_string());
                }

                move_directory_with_fallback(&directory_path, &target_directory)?;
                directory_path = target_directory;
            }
        }
    }

    apply_launch_settings(&mut config, &payload);
    apply_live_settings(&mut config, &payload);
    write_synced_mserve_json(&directory_path, &config)?;

    Ok(UpdateServerSettingsResult {
        directory: directory_path.to_string_lossy().to_string(),
        file: config.file,
        provider: config.provider,
        telemetry_host: config.telemetry_host,
        telemetry_port: config.telemetry_port,
        staged: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::support::get_runtime_config;

    fn read_properties(directory: &Path) -> String {
        fs::read_to_string(directory.join("server.properties")).unwrap()
    }

    #[test]
    fn turning_rcon_off_turns_it_off_in_server_properties_once() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("mserve.json"), r#"{"id":"srv"}"#).unwrap();
        fs::write(
            dir.path().join("server.properties"),
            "enable-rcon=true\nrcon.port=25575\nrcon.password=secret\nmotd=x\n",
        )
        .unwrap();
        assert!(is_rcon_managed(dir.path()));

        set_server_rcon_blocking(dir.path(), false).unwrap();
        assert!(!is_rcon_managed(dir.path()));
        assert!(!get_runtime_config(dir.path()).unwrap().rcon_enabled());
        // The port and password stay, so turning it back on reuses them.
        assert_eq!(
            read_properties(dir.path()),
            "enable-rcon=false\nrcon.port=25575\nrcon.password=secret\nmotd=x\n"
        );

        // Back on: the next start provisions it, so the file is left alone now.
        set_server_rcon_blocking(dir.path(), true).unwrap();
        assert!(is_rcon_managed(dir.path()));
        assert!(read_properties(dir.path()).starts_with("enable-rcon=false\n"));
    }

    #[test]
    fn turning_rcon_off_without_server_properties_creates_nothing() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("mserve.json"), r#"{"id":"srv"}"#).unwrap();
        set_server_rcon_blocking(dir.path(), false).unwrap();
        assert!(!dir.path().join("server.properties").exists());
        assert!(!is_rcon_managed(dir.path()));
    }

    #[test]
    fn sleep_settings_save_only_their_fields_and_do_not_need_the_toggle() {
        let dir = tempfile::tempdir().unwrap();
        let directory = dir.path().to_string_lossy().to_string();
        fs::write(
            dir.path().join("mserve.json"),
            r#"{"id":"srv","ram":4.0,"sleep_enabled":false}"#,
        )
        .unwrap();

        // Idle time and MOTD save with auto-sleep off.
        set_server_sleep_settings(directory.clone(), false, 30, "  Napping".to_string()).unwrap();
        let config = get_runtime_config(dir.path()).unwrap();
        assert!(!config.sleep_enabled);
        assert_eq!(config.sleep_idle_minutes, Some(30));
        assert_eq!(config.sleep_motd.as_deref(), Some("  Napping"));
        assert_eq!(config.ram, Some(4.0));

        // Idle time never drops below a minute; a blank MOTD is the default one.
        set_server_sleep_settings(directory, true, 0, "   ".to_string()).unwrap();
        let config = get_runtime_config(dir.path()).unwrap();
        assert!(config.sleep_enabled);
        assert_eq!(config.sleep_idle_minutes, Some(1));
        assert_eq!(config.sleep_motd.as_deref(), Some(DEFAULT_SLEEP_MOTD));
    }

    #[test]
    fn the_whitelist_prompt_saves_only_its_field_and_never_stages() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("mserve.json"),
            r#"{"id":"srv","file":"server.jar","ram":4.0,"sleep_enabled":true}"#,
        )
        .unwrap();
        let directory = dir.path().to_string_lossy().to_string();

        set_server_whitelist_join_prompt(directory.clone(), "auto-hide".to_string()).unwrap();

        let config = get_runtime_config(dir.path()).unwrap();
        assert!(config.sleep_enabled);
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("mserve.json")).unwrap())
                .unwrap();
        assert_eq!(written["whitelist_join_prompt"], json!("auto-hide"));
        assert!(!dir.path().join(".mserve-pending.json").exists());

        // An unknown mode is refused and leaves the file alone.
        assert!(set_server_whitelist_join_prompt(directory, "sometimes".to_string()).is_err());
        let written: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("mserve.json")).unwrap())
                .unwrap();
        assert_eq!(written["whitelist_join_prompt"], json!("auto-hide"));
    }

    #[test]
    fn a_backup_settings_save_leaves_auto_restart_to_the_settings_form() {
        // BUG-106: it wrote the page's copy straight to mserve.json, past the
        // run in progress and the settings form's pending value.
        let dir = saved_server();
        let directory = dir.path().to_string_lossy().to_string();
        stage_server_settings_blocking(
            &directory,
            &form(dir.path(), json!({ "auto_restart": true })),
        )
        .unwrap();
        let save_backup_settings = || {
            update_server_backup_settings(
                directory.clone(),
                5,
                vec!["on_close".to_string()],
                30,
                None,
                None,
                None,
                None,
            )
            .unwrap();
        };

        save_backup_settings();
        assert!(!get_runtime_config(dir.path()).unwrap().auto_restart);

        // The next start applies the pending value; a save after it keeps it.
        apply_pending_before_save(None, &directory);
        save_backup_settings();
        assert!(get_runtime_config(dir.path()).unwrap().auto_restart);
        assert_eq!(read_saved_config(dir.path()).unwrap().0.storage_limit, 5);
    }

    #[test]
    fn sleep_settings_need_a_managed_server() {
        let dir = tempfile::tempdir().unwrap();
        let directory = dir.path().to_string_lossy().to_string();
        assert!(set_server_sleep_settings(directory, true, 5, "x".to_string()).is_err());
    }

    const PROVIDER: &str = r#"{"name":"paper","file":"server.jar","provider_version":"1",
        "minecraft_version":"1.21.3","jdk_versions":[21],"supported_telemetry":[],"stable":true}"#;

    fn saved_server() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("mserve.json"),
            format!(
                r#"{{"id":"srv","file":"server.jar","ram":4.0,"auto_restart":false,"provider":{PROVIDER}}}"#
            ),
        )
        .unwrap();
        fs::write(dir.path().join("server.jar"), "old jar").unwrap();
        dir
    }

    /// The form as the page sends it, with `changes` over the saved values.
    fn form(directory: &Path, changes: Value) -> UpdateServerSettingsPayload {
        let mut payload = json!({
            "directory": directory.to_string_lossy(),
            "ram": 4.0,
            "storage_limit": 50,
            "auto_backup": [],
            "auto_backup_interval": 60,
            "auto_restart": false,
            "custom_flags": [],
            "java_installation": null,
            "provider": serde_json::from_str::<Value>(PROVIDER).unwrap(),
            "telemetry_host": null,
            "telemetry_port": null,
            "jar_swap_path": null,
            "new_directory": null,
            "backup_policy": null,
            "backup_max_count": null,
            "backup_max_age_days": null,
            "backup_scope": null,
        });
        for (key, value) in changes.as_object().unwrap() {
            payload[key] = value.clone();
        }
        serde_json::from_value(payload).unwrap()
    }

    fn saved_ram(directory: &Path) -> Option<f64> {
        get_runtime_config(directory).unwrap().ram
    }

    #[test]
    fn the_form_saved_while_the_jvm_runs_stages_only_what_changed() {
        let dir = saved_server();
        let directory = dir.path().to_string_lossy().to_string();

        let result =
            stage_server_settings_blocking(&directory, &form(dir.path(), json!({ "ram": 6.0 })))
                .unwrap();

        assert!(result.staged);
        assert_eq!(saved_ram(dir.path()), Some(4.0));
        let pending = crate::app::support::read_pending_settings(dir.path()).unwrap();
        assert_eq!(pending.mserve.keys().collect::<Vec<_>>(), ["ram"]);
        assert_eq!(pending.mserve["ram"], json!(6.0));

        // Saving the saved value again leaves nothing pending.
        stage_server_settings_blocking(&directory, &form(dir.path(), json!({}))).unwrap();
        assert!(!dir.path().join(".mserve-pending.json").exists());
    }

    #[test]
    fn a_running_server_cannot_be_renamed_or_moved() {
        let dir = saved_server();
        let directory = dir.path().to_string_lossy().to_string();
        let moved = dir.path().with_file_name("elsewhere");

        let err = stage_server_settings_blocking(
            &directory,
            &form(
                dir.path(),
                json!({ "new_directory": moved.to_string_lossy() }),
            ),
        )
        .unwrap_err();

        assert_eq!(err, "Stop the server before renaming or moving it.");
        // Its own directory is no move.
        stage_server_settings_blocking(
            &directory,
            &form(dir.path(), json!({ "new_directory": directory })),
        )
        .unwrap();
    }

    #[test]
    fn a_jar_swap_while_running_is_copied_in_and_applied_by_the_next_start() {
        let dir = saved_server();
        let directory = dir.path().to_string_lossy().to_string();
        let downloads = tempfile::tempdir().unwrap();
        let new_jar = downloads.path().join("paper-1.21.4.jar");
        fs::write(&new_jar, "new jar").unwrap();

        stage_server_settings_blocking(
            &directory,
            &form(
                dir.path(),
                json!({ "jar_swap_path": new_jar.to_string_lossy() }),
            ),
        )
        .unwrap();

        assert_eq!(
            fs::read_to_string(dir.path().join("server.jar")).unwrap(),
            "old jar"
        );
        // The wizard's download folder is swept, so the jar waits in the server's own.
        fs::remove_file(&new_jar).unwrap();
        let report = crate::app::support::apply_pending_settings(dir.path());
        assert_eq!(report.lines(), ["Applied 1 pending setting."]);
        assert_eq!(
            fs::read_to_string(dir.path().join("server.jar")).unwrap(),
            "new jar"
        );
    }

    #[test]
    fn a_save_with_no_jvm_lands_on_top_of_the_pending_set() {
        let dir = saved_server();
        let directory = dir.path().to_string_lossy().to_string();
        stage_server_settings_blocking(
            &directory,
            &form(dir.path(), json!({ "ram": 6.0, "auto_restart": true })),
        )
        .unwrap();

        // The server stopped; the page shows the pending values and saves them
        // with one more edit.
        apply_pending_before_save(None, &directory);
        update_server_settings_blocking(
            &directory,
            form(dir.path(), json!({ "ram": 8.0, "auto_restart": true })),
        )
        .unwrap();

        let config = get_runtime_config(dir.path()).unwrap();
        assert_eq!(config.ram, Some(8.0));
        assert!(config.auto_restart);
        assert!(!dir.path().join(".mserve-pending.json").exists());
    }

    #[test]
    fn rcon_changed_while_running_is_staged_and_unstaged() {
        let dir = saved_server();
        stage_server_rcon(dir.path(), false).unwrap();
        assert!(is_rcon_managed(dir.path()));
        assert!(!rcon_managed_after_pending(dir.path()));

        stage_server_rcon(dir.path(), true).unwrap();
        assert!(!dir.path().join(".mserve-pending.json").exists());
    }

    #[test]
    fn rcon_off_survives_a_settings_rewrite() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("mserve.json"), r#"{"id":"srv"}"#).unwrap();
        set_server_rcon_blocking(dir.path(), false).unwrap();
        let raw = fs::read_to_string(dir.path().join("mserve.json")).unwrap();
        let object = parse_mserve_top_level_object(&raw).unwrap();
        let config = sanitize_mserve_value_config(dir.path(), &object);
        write_synced_mserve_json(dir.path(), &config).unwrap();
        assert!(!is_rcon_managed(dir.path()));
    }
}
