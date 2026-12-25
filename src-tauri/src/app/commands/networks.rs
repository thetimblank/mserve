use super::super::support::{
    PendingFile, patch_mserve_json, read_optional_file, read_pending_settings, replace_file,
    update_pending_settings, write_file_creating_dirs,
};
use super::super::{Deserialize, RuntimeState, Serialize, ServerRuntime};
use super::config_files::{PropertiesSave, lock_properties_save, stage_text_file};
use super::{SettingsSaveOutcome, apply_pending_before_save, run_blocking};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::State;

type Processes = Arc<Mutex<HashMap<String, ServerRuntime>>>;

const TELEMETRY_PORT_KEY: &str = "telemetry_port";

const NETWORKS_CONFIG_FILE_NAME: &str = "networks.json";

/// Relative paths (under a server directory) that the network system is allowed
/// to read/write outside of the top-level managed-config whitelist. These are the
/// extra files player forwarding needs: Velocity's secret and Paper's config
/// (`paper.yml` before 1.19). The nested one must also be listed in
/// `NESTED_STAGEABLE_FILES`, or a staged copy of it is dropped.
const MANAGED_NETWORK_FILE_NAMES: [&str; 3] =
    ["forwarding.secret", "config/paper-global.yml", "paper.yml"];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NetworksConfigReadPayload {
    root_path: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NetworksConfigWritePayload {
    root_path: String,
    content: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NetworksConfigContent {
    /// `None` when the networks file has not been created yet.
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerNetworkFileReadPayload {
    directory: String,
    relative: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerNetworkFileWritePayload {
    directory: String,
    relative: String,
    content: String,
    /// The text the caller read before editing it, if the file existed.
    loaded_content: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerNetworkFileContent {
    relative: String,
    exists: bool,
    /// `None` when the file does not exist yet.
    content: Option<String>,
    /// The server's JVM was running, so the file was staged for its next start.
    staged: bool,
}

fn resolve_networks_config_path(root_path: &str) -> Result<PathBuf, String> {
    let trimmed = root_path.trim();
    if trimmed.is_empty() {
        return Err("Servers root path is required.".to_string());
    }

    Ok(PathBuf::from(trimmed).join(NETWORKS_CONFIG_FILE_NAME))
}

/// Normalize and validate a network-managed relative file path, rejecting any
/// path traversal or absolute components. Returns the canonical whitelist entry.
fn normalize_managed_network_file(relative: &str) -> Result<&'static str, String> {
    let normalized = relative.trim().replace('\\', "/").to_lowercase();
    if normalized.is_empty() {
        return Err("Network file path is required.".to_string());
    }

    MANAGED_NETWORK_FILE_NAMES
        .iter()
        .copied()
        .find(|candidate| *candidate == normalized)
        .ok_or_else(|| format!("Unsupported network file: {relative}"))
}

fn resolve_server_network_file_path(
    directory: &str,
    relative: &str,
) -> Result<(PathBuf, &'static str), String> {
    let directory_path = PathBuf::from(directory.trim());
    if !directory_path.exists() || !directory_path.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }

    let resolved = normalize_managed_network_file(relative)?;

    // Defense in depth: ensure the resolved relative path has no traversal
    // components even though it comes from a fixed whitelist.
    let relative_path = Path::new(resolved);
    if relative_path
        .components()
        .any(|component| matches!(component, Component::ParentDir | Component::RootDir))
    {
        return Err("Invalid network file path.".to_string());
    }

    Ok((directory_path.join(relative_path), resolved))
}

#[tauri::command]
pub(in crate::app) fn read_networks_config(
    payload: NetworksConfigReadPayload,
) -> Result<NetworksConfigContent, String> {
    let path = resolve_networks_config_path(&payload.root_path)?;
    Ok(NetworksConfigContent {
        content: read_optional_file(&path)?,
    })
}

#[tauri::command]
pub(in crate::app) fn write_networks_config(
    payload: NetworksConfigWritePayload,
) -> Result<NetworksConfigContent, String> {
    let path = resolve_networks_config_path(&payload.root_path)?;
    write_file_creating_dirs(&path, &payload.content)?;
    Ok(NetworksConfigContent {
        content: Some(payload.content),
    })
}

/// The file as it will be on the server's next start: a staged copy while one
/// waits, else what is on disk.
#[tauri::command]
pub(in crate::app) fn read_server_network_file(
    payload: ServerNetworkFileReadPayload,
) -> Result<ServerNetworkFileContent, String> {
    let (file_path, relative) =
        resolve_server_network_file_path(&payload.directory, &payload.relative)?;

    // An unreadable sidecar shows the file as it is; the next start reports it.
    let staged = read_pending_settings(Path::new(payload.directory.trim()))
        .ok()
        .and_then(|pending| match pending.files.get(relative) {
            Some(PendingFile::Text { content, .. }) => Some(content.clone()),
            _ => None,
        });
    let is_staged = staged.is_some();
    let content = match staged {
        Some(content) => Some(content),
        None => read_optional_file(&file_path)?,
    };
    Ok(ServerNetworkFileContent {
        relative: relative.to_string(),
        exists: content.is_some(),
        content,
        staged: is_staged,
    })
}

/// Writes a network file, or stages it for the next start while the server's
/// JVM runs (it reads these at boot, and Paper writes its config back).
fn write_server_network_file_blocking(
    payload: ServerNetworkFileWritePayload,
    processes: &Processes,
    app: Option<&tauri::AppHandle>,
) -> Result<ServerNetworkFileContent, String> {
    let (file_path, relative) =
        resolve_server_network_file_path(&payload.directory, &payload.relative)?;

    let staged = match lock_properties_save(&payload.directory, processes)? {
        PropertiesSave::Stage => {
            stage_text_file(
                Path::new(payload.directory.trim()),
                relative,
                payload.content.clone(),
                payload.loaded_content.as_deref(),
            )?
            .staged
        }
        PropertiesSave::Write(_guard) => {
            apply_pending_before_save(app, &payload.directory);
            if let Some(parent) = file_path.parent() {
                fs::create_dir_all(parent).map_err(|err| err.to_string())?;
            }
            replace_file(&file_path, payload.content.as_bytes())
                .map_err(|err| format!("Could not write {relative}: {err}"))?;
            false
        }
    };
    Ok(ServerNetworkFileContent {
        relative: relative.to_string(),
        exists: true,
        content: Some(payload.content),
        staged,
    })
}

#[tauri::command]
pub(in crate::app) async fn write_server_network_file(
    payload: ServerNetworkFileWritePayload,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<ServerNetworkFileContent, String> {
    let processes = state.processes.clone();
    run_blocking(move || write_server_network_file_blocking(payload, &processes, Some(&app))).await
}

fn mserve_json_object(directory: &Path) -> Result<Map<String, Value>, String> {
    let raw = fs::read_to_string(directory.join("mserve.json"))
        .map_err(|err| format!("Could not read mserve.json: {err}"))?;
    serde_json::from_str(&raw).map_err(|err| format!("mserve.json is not valid: {err}"))
}

/// The port mserve checks the server on (mserve.json `telemetry_port`), with a
/// change waiting for the next start. `None` when the file doesn't set one.
#[tauri::command]
pub(in crate::app) fn get_server_network_port(directory: String) -> Result<Option<u16>, String> {
    let directory_path = PathBuf::from(directory.trim());
    let staged = read_pending_settings(&directory_path)
        .ok()
        .and_then(|pending| pending.mserve.get(TELEMETRY_PORT_KEY).cloned());
    let value = match staged {
        Some(value) => Some(value),
        None => mserve_json_object(&directory_path)?.remove(TELEMETRY_PORT_KEY),
    };
    Ok(value
        .and_then(|value| value.as_u64())
        .and_then(|value| u16::try_from(value).ok())
        .filter(|port| *port > 0))
}

fn set_server_network_port_blocking(
    directory: &str,
    port: u16,
    processes: &Processes,
    app: Option<&tauri::AppHandle>,
) -> Result<SettingsSaveOutcome, String> {
    if port == 0 {
        return Err("Port must be between 1 and 65535.".to_string());
    }
    let directory_path = PathBuf::from(directory.trim());
    match lock_properties_save(directory, processes)? {
        PropertiesSave::Stage => {
            let saved = mserve_json_object(&directory_path)?;
            update_pending_settings(&directory_path, |pending| {
                pending.stage_mserve(&saved, [(TELEMETRY_PORT_KEY.to_string(), json!(port))]);
                Ok(())
            })?;
            Ok(SettingsSaveOutcome { staged: true })
        }
        PropertiesSave::Write(_guard) => {
            apply_pending_before_save(app, directory);
            patch_mserve_json(&directory_path, &[(TELEMETRY_PORT_KEY, json!(port))])?;
            Ok(SettingsSaveOutcome { staged: false })
        }
    }
}

/// Keeps the port mserve checks in step with the one a network assigns: the
/// proxy's public port, or a backend's. Staged while the server's JVM runs,
/// like the config files that change with it.
#[tauri::command]
pub(in crate::app) async fn set_server_network_port(
    directory: String,
    port: u16,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<SettingsSaveOutcome, String> {
    let processes = state.processes.clone();
    run_blocking(move || set_server_network_port_blocking(&directory, port, &processes, Some(&app)))
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::commands::new_runtime;
    use crate::app::support::{PENDING_SETTINGS_FILE, apply_pending_settings, server_key};
    use crate::app::{LifecycleState, RuntimeServerConfig};

    const PAPER_GLOBAL: &str = "config/paper-global.yml";

    fn server() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("mserve.json"),
            r#"{"id":"srv","file":"server.jar","telemetry_port":25565}"#,
        )
        .unwrap();
        dir
    }

    fn online(directory: &Path) -> Processes {
        let directory = directory.to_string_lossy().to_string();
        let key = server_key(&directory);
        let runtime = new_runtime(
            directory,
            &key,
            &RuntimeServerConfig::default(),
            "127.0.0.1".to_string(),
            25565,
            1,
            LifecycleState::Online,
        );
        Arc::new(Mutex::new(HashMap::from([(key, runtime)])))
    }

    fn write(
        directory: &Path,
        relative: &str,
        content: &str,
        processes: &Processes,
    ) -> Result<ServerNetworkFileContent, String> {
        write_server_network_file_blocking(
            ServerNetworkFileWritePayload {
                directory: directory.to_string_lossy().to_string(),
                relative: relative.to_string(),
                content: content.to_string(),
                loaded_content: None,
            },
            processes,
            None,
        )
    }

    fn read(directory: &Path, relative: &str) -> ServerNetworkFileContent {
        read_server_network_file(ServerNetworkFileReadPayload {
            directory: directory.to_string_lossy().to_string(),
            relative: relative.to_string(),
        })
        .unwrap()
    }

    #[test]
    fn a_stopped_server_gets_the_file_written_with_its_folder() {
        let dir = server();
        let saved = write(dir.path(), PAPER_GLOBAL, "a: 1\n", &Processes::default()).unwrap();
        assert!(!saved.staged);
        assert_eq!(
            fs::read_to_string(dir.path().join("config").join("paper-global.yml")).unwrap(),
            "a: 1\n"
        );
        assert!(!dir.path().join(PENDING_SETTINGS_FILE).exists());
    }

    #[test]
    fn a_running_server_gets_its_network_files_staged_until_the_next_start() {
        // BUG-087
        let dir = server();
        fs::create_dir(dir.path().join("config")).unwrap();
        fs::write(dir.path().join("config").join("paper-global.yml"), "a: 1\n").unwrap();
        let processes = online(dir.path());

        for (file, content) in [(PAPER_GLOBAL, "a: 2\n"), ("forwarding.secret", "s3cret\n")] {
            assert!(write(dir.path(), file, content, &processes).unwrap().staged);
            let view = read(dir.path(), file);
            assert_eq!(view.content.as_deref(), Some(content));
            assert!(view.staged);
        }
        assert_eq!(
            fs::read_to_string(dir.path().join("config").join("paper-global.yml")).unwrap(),
            "a: 1\n"
        );
        assert!(!dir.path().join("forwarding.secret").exists());

        let report = apply_pending_settings(dir.path());

        assert_eq!(report.failures, Vec::<String>::new());
        assert_eq!(report.applied, 2);
        assert_eq!(
            fs::read_to_string(dir.path().join("config").join("paper-global.yml")).unwrap(),
            "a: 2\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("forwarding.secret")).unwrap(),
            "s3cret\n"
        );
    }

    #[test]
    fn a_staged_file_keeps_the_server_version_it_would_overwrite() {
        let dir = server();
        let processes = online(dir.path());
        write(dir.path(), PAPER_GLOBAL, "mine: 1\n", &processes).unwrap();
        // The server wrote its own file while the change waited.
        fs::create_dir(dir.path().join("config")).unwrap();
        fs::write(
            dir.path().join("config").join("paper-global.yml"),
            "theirs\n",
        )
        .unwrap();

        apply_pending_settings(dir.path());

        assert_eq!(
            fs::read_to_string(dir.path().join("config").join("paper-global.yml.bak")).unwrap(),
            "theirs\n"
        );
    }

    #[test]
    fn only_the_listed_files_can_be_written() {
        let dir = server();
        for relative in [
            "../forwarding.secret",
            "config/../forwarding.secret",
            "config/other.yml",
            "server.properties",
            "/etc/passwd",
            "C:\\forwarding.secret",
        ] {
            assert!(
                write(dir.path(), relative, "x", &Processes::default()).is_err(),
                "{relative}"
            );
        }
    }

    #[test]
    fn the_checked_port_is_staged_while_the_server_runs() {
        let dir = server();
        let directory = dir.path().to_string_lossy().to_string();
        let port = || get_server_network_port(directory.clone()).unwrap();
        assert_eq!(port(), Some(25565));

        let processes = online(dir.path());
        assert!(
            set_server_network_port_blocking(&directory, 25566, &processes, None)
                .unwrap()
                .staged
        );
        assert_eq!(port(), Some(25566));
        assert_eq!(
            mserve_json_object(dir.path()).unwrap()["telemetry_port"],
            json!(25565)
        );

        // A save on the stopped server applies what waits, then writes.
        set_server_network_port_blocking(&directory, 25570, &Processes::default(), None).unwrap();
        assert_eq!(port(), Some(25570));
        assert!(!dir.path().join(PENDING_SETTINGS_FILE).exists());
    }
}
