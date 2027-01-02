use super::super::support::{
    PendingFile, file_read_error, not_utf8_text_error, patch_mserve_json, read_optional_file,
    read_pending_settings, read_user_config_file, replace_file, update_pending_settings,
    write_file_creating_dirs,
};
use super::super::{Deserialize, RuntimeState, Serialize, ServerRuntime};
use super::config_files::{
    PropertiesSave, keep_disk_changes, lock_properties_save, stage_text_file,
};
use super::{SettingsSaveOutcome, apply_pending_before_save, run_blocking};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fs;
use std::io;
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
const MANAGED_NETWORK_FILE_NAMES: [&str; 3] = [
    FORWARDING_SECRET_FILE,
    "config/paper-global.yml",
    "paper.yml",
];

const FORWARDING_SECRET_FILE: &str = "forwarding.secret";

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
    /// The text the caller read before editing it, empty when there was no file.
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
    /// Set by a write when another version of the file was kept as `<file>.bak`.
    warning: Option<String>,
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
/// waits, else what is on disk (without what a seamless-wake run changed in it).
#[tauri::command]
pub(in crate::app) fn read_server_network_file(
    payload: ServerNetworkFileReadPayload,
) -> Result<ServerNetworkFileContent, String> {
    let (_, relative) = resolve_server_network_file_path(&payload.directory, &payload.relative)?;
    let directory = Path::new(payload.directory.trim());

    // An unreadable sidecar shows the file as it is; the next start reports it.
    let staged = read_pending_settings(directory).ok().and_then(|pending| {
        match pending.files.get(relative) {
            Some(PendingFile::Text { content, .. }) => Some(content.clone()),
            _ => None,
        }
    });
    let is_staged = staged.is_some();
    let content = match staged {
        Some(content) => Some(content),
        None => match read_user_config_file(directory, relative) {
            Ok(bytes) => Some(String::from_utf8(bytes).map_err(|_| not_utf8_text_error(relative))?),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(file_read_error(relative, &err)),
        },
    };
    Ok(ServerNetworkFileContent {
        relative: relative.to_string(),
        exists: content.is_some(),
        content,
        staged: is_staged,
        warning: None,
    })
}

/// Writes a network file, or stages it for the next start while the server's
/// JVM runs (it reads these at boot, and Paper writes its config back). A version
/// that changed since the caller read it is kept as `<file>.bak`.
fn write_server_network_file_blocking(
    payload: ServerNetworkFileWritePayload,
    processes: &Processes,
    app: Option<&tauri::AppHandle>,
) -> Result<ServerNetworkFileContent, String> {
    let (file_path, relative) =
        resolve_server_network_file_path(&payload.directory, &payload.relative)?;
    let directory = Path::new(payload.directory.trim());
    let loaded = payload.loaded_content.as_deref();

    let (content, staged, mut warning) = match lock_properties_save(&payload.directory, processes)?
    {
        PropertiesSave::Stage => {
            let saved = stage_text_file(directory, relative, payload.content, loaded)?;
            (saved.content, saved.staged, saved.warning)
        }
        PropertiesSave::Write(_guard) => {
            apply_pending_before_save(app, &payload.directory);
            let (content, warning) =
                keep_disk_changes(directory, relative, loaded, payload.content)?;
            if let Some(parent) = file_path.parent() {
                fs::create_dir_all(parent).map_err(|err| err.to_string())?;
            }
            replace_file(&file_path, content.as_bytes())
                .map_err(|err| format!("Could not write {relative}: {err}"))?;
            (content, false, warning)
        }
    };
    if relative == FORWARDING_SECRET_FILE {
        warning = warning.map(|kept| {
            format!("{kept} The proxy uses this network's secret. Delete the backup once you don't need the other one.")
        });
    }
    Ok(ServerNetworkFileContent {
        relative: relative.to_string(),
        exists: true,
        content: Some(content),
        staged,
        warning,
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
    use crate::app::support::{
        PENDING_SETTINGS_FILE, apply_pending_settings, plan_server_files, restore_server_files,
        rewrite_server_files, server_key,
    };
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

    /// Writes to a stopped server what was planned from `loaded`.
    fn write_planned(
        directory: &Path,
        relative: &str,
        loaded: Option<&str>,
        content: &str,
    ) -> ServerNetworkFileContent {
        write_server_network_file_blocking(
            ServerNetworkFileWritePayload {
                directory: directory.to_string_lossy().to_string(),
                relative: relative.to_string(),
                content: content.to_string(),
                loaded_content: loaded.map(str::to_string),
            },
            &Processes::default(),
            None,
        )
        .unwrap()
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
    fn a_file_changed_on_disk_since_it_was_planned_is_kept_as_a_backup() {
        // BUG-136
        for relative in MANAGED_NETWORK_FILE_NAMES {
            let dir = server();
            let path = dir.path().join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "theirs: 1\n").unwrap();

            let saved = write_planned(dir.path(), relative, Some("planned: 1\n"), "mine: 1\n");

            let warning = saved.warning.unwrap();
            assert!(warning.contains(&format!("{relative}.bak")), "{warning}");
            assert!(!warning.contains('\u{2014}'), "{warning}");
            assert_eq!(fs::read_to_string(&path).unwrap(), "mine: 1\n");
            let backup = fs::read_to_string(dir.path().join(format!("{relative}.bak")));
            assert_eq!(backup.ok().as_deref(), Some("theirs: 1\n"), "{relative}");
        }
    }

    #[test]
    fn a_file_created_since_it_was_planned_is_kept_as_a_backup() {
        // BUG-136: the server's first start wrote its own.
        let dir = server();
        fs::write(dir.path().join(FORWARDING_SECRET_FILE), "theirs\n").unwrap();

        let saved = write_planned(dir.path(), FORWARDING_SECRET_FILE, Some(""), "mine\n");

        let warning = saved.warning.unwrap();
        assert!(warning.contains("Delete the backup"), "{warning}");
        assert!(!warning.contains("theirs"), "{warning}");
        assert_eq!(
            fs::read_to_string(dir.path().join("forwarding.secret.bak")).unwrap(),
            "theirs\n"
        );
    }

    #[test]
    fn the_network_s_own_writes_are_not_an_outside_change() {
        let dir = server();
        let backup = dir.path().join(format!("{PAPER_GLOBAL}.bak"));
        // No file yet, then planned from the last write, then the same write again.
        for (loaded, content) in [("", "a: 1\n"), ("a: 1\n", "a: 2\n"), ("a: 1\n", "a: 2\n")] {
            let saved = write_planned(dir.path(), PAPER_GLOBAL, Some(loaded), content);
            assert_eq!(saved.warning, None);
        }
        // Planned from what was staged: the write applies that first.
        write(dir.path(), PAPER_GLOBAL, "a: 3\n", &online(dir.path())).unwrap();
        let saved = write_planned(dir.path(), PAPER_GLOBAL, Some("a: 3\n"), "a: 4\n");

        assert_eq!(saved.warning, None);
        assert!(!backup.exists());
    }

    #[test]
    fn a_staged_version_is_kept_before_its_folder_exists() {
        // BUG-137
        let dir = server();
        let processes = online(dir.path());
        write(dir.path(), PAPER_GLOBAL, "first: 1\n", &processes).unwrap();

        let saved = write_server_network_file_blocking(
            ServerNetworkFileWritePayload {
                directory: dir.path().to_string_lossy().to_string(),
                relative: PAPER_GLOBAL.to_string(),
                content: "second: 1\n".to_string(),
                loaded_content: Some(String::new()),
            },
            &processes,
            None,
        )
        .unwrap();

        assert!(saved.staged);
        assert!(saved.warning.unwrap().contains("paper-global.yml.bak"));
        assert_eq!(
            fs::read_to_string(dir.path().join(format!("{PAPER_GLOBAL}.bak"))).unwrap(),
            "first: 1\n"
        );
    }

    /// Starts a seamless-wake run of a Paper server with `text` in `relative`:
    /// its file then has mserve's `proxy-protocol: true`, which this returns.
    fn start_relayed_run(directory: &Path, relative: &str, text: &str) -> String {
        let path = directory.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        let version = if relative == PAPER_GLOBAL {
            "1.21.4"
        } else {
            "1.18.2"
        };
        let key = plan_server_files(directory, version, &[]).unwrap();
        rewrite_server_files(directory, key, 25565, 51234).unwrap();
        let rewritten = fs::read_to_string(&path).unwrap();
        assert!(
            rewritten.contains("proxy-protocol: true"),
            "{relative}: {rewritten}"
        );
        rewritten
    }

    /// Plans a network change the way the Network tab does (from the text it
    /// reads) and saves it. Returns the planned text.
    fn turn_forwarding_on(directory: &Path, relative: &str, processes: &Processes) -> String {
        let loaded = read(directory, relative).content.unwrap();
        let planned = loaded.replace("enabled: false", "enabled: true");
        assert_ne!(planned, loaded);
        let saved = write_server_network_file_blocking(
            ServerNetworkFileWritePayload {
                directory: directory.to_string_lossy().to_string(),
                relative: relative.to_string(),
                content: planned.clone(),
                loaded_content: Some(loaded),
            },
            processes,
            None,
        )
        .unwrap();
        assert_eq!(saved.warning, None);
        planned
    }

    fn has_backup(directory: &Path, relative: &str) -> bool {
        directory.join(format!("{relative}.bak")).exists()
    }

    #[test]
    fn a_network_change_during_a_relayed_run_keeps_the_users_proxy_protocol() {
        // BUG-152: the value before the run, and after the next start.
        for (relative, before, after) in [
            (
                PAPER_GLOBAL,
                "proxies:\n  proxy-protocol: false\n  velocity:\n    enabled: false\n",
                "proxies:\n  proxy-protocol: false\n  velocity:\n    enabled: true\n",
            ),
            (
                PAPER_GLOBAL,
                "proxies:\r\n  proxy-protocol: 'false' # mine\r\n  velocity:\r\n    enabled: false\r\n",
                "proxies:\r\n  proxy-protocol: false # mine\r\n  velocity:\r\n    enabled: true\r\n",
            ),
            // The key was missing, which means off.
            (
                PAPER_GLOBAL,
                "proxies:\n  velocity:\n    enabled: false\n",
                "proxies:\n  proxy-protocol: false\n  velocity:\n    enabled: true\n",
            ),
            (
                "paper.yml",
                "settings:\n  velocity-support:\n    enabled: false\n  proxy-protocol: false\n",
                "settings:\n  velocity-support:\n    enabled: true\n  proxy-protocol: false\n",
            ),
            (
                "paper.yml",
                "settings:\n  velocity-support:\n    enabled: false\n",
                "settings:\n  proxy-protocol: false\n  velocity-support:\n    enabled: true\n",
            ),
        ] {
            let dir = server();
            let running_file = start_relayed_run(dir.path(), relative, before);

            let planned = turn_forwarding_on(dir.path(), relative, &online(dir.path()));

            let view = read(dir.path(), relative);
            assert!(view.staged);
            assert_eq!(view.content.as_deref(), Some(planned.as_str()));
            // The running server still needs its own file.
            let path = dir.path().join(relative);
            assert_eq!(fs::read_to_string(&path).unwrap(), running_file);

            restore_server_files(dir.path()).unwrap();
            let report = apply_pending_settings(dir.path());

            assert_eq!(fs::read_to_string(&path).unwrap(), after, "{before}");
            assert_eq!(report.notes, Vec::<String>::new(), "{before}");
            assert_eq!(report.failures, Vec::<String>::new());
            assert!(!has_backup(dir.path(), relative), "{before}");
        }
    }

    #[test]
    fn a_relayed_run_that_moved_paper_yml_keeps_the_users_proxy_protocol() {
        // BUG-152: a Paper update copied mserve's value into the global config.
        let dir = server();
        start_relayed_run(
            dir.path(),
            "paper.yml",
            "settings:\n  proxy-protocol: false\n",
        );
        let path = dir.path().join(PAPER_GLOBAL);
        fs::create_dir(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            "proxies:\n  proxy-protocol: true\n  velocity:\n    enabled: false\n",
        )
        .unwrap();

        turn_forwarding_on(dir.path(), PAPER_GLOBAL, &online(dir.path()));
        restore_server_files(dir.path()).unwrap();
        let report = apply_pending_settings(dir.path());

        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "proxies:\n  proxy-protocol: false\n  velocity:\n    enabled: true\n"
        );
        assert_eq!(report.notes, Vec::<String>::new());
        assert!(!has_backup(dir.path(), PAPER_GLOBAL));
    }

    #[test]
    fn undoing_a_network_change_during_a_relayed_run_leaves_nothing_staged() {
        // BUG-152
        let dir = server();
        start_relayed_run(
            dir.path(),
            PAPER_GLOBAL,
            "proxies:\n  proxy-protocol: false\n  velocity:\n    enabled: false\n",
        );
        let processes = online(dir.path());
        let planned = turn_forwarding_on(dir.path(), PAPER_GLOBAL, &processes);

        let undone = planned.replace("enabled: true", "enabled: false");
        let saved = write(dir.path(), PAPER_GLOBAL, &undone, &processes).unwrap();

        assert!(!saved.staged);
        assert!(!dir.path().join(PENDING_SETTINGS_FILE).exists());
        assert_eq!(
            read(dir.path(), PAPER_GLOBAL).content.as_deref(),
            Some("proxies:\n  proxy-protocol: false\n  velocity:\n    enabled: false\n")
        );
    }

    #[test]
    fn a_network_change_after_a_relayed_run_mserve_never_saw_end_keeps_no_backup() {
        // BUG-152: the sidecar and its rewrite are still there, with a change
        // staged during the run.
        let before = "proxies:\n  velocity:\n    enabled: false\n    secret: ''\n";
        let dir = server();
        start_relayed_run(dir.path(), PAPER_GLOBAL, before);
        let staged = turn_forwarding_on(dir.path(), PAPER_GLOBAL, &online(dir.path()));

        let changed = staged.replace("secret: ''", "secret: abc");
        let saved = write_planned(dir.path(), PAPER_GLOBAL, Some(&staged), &changed);
        restore_server_files(dir.path()).unwrap();

        assert_eq!(saved.warning, None);
        assert!(!has_backup(dir.path(), PAPER_GLOBAL));
        assert_eq!(
            read(dir.path(), PAPER_GLOBAL).content.as_deref(),
            Some(
                "proxies:\n  proxy-protocol: false\n  velocity:\n    enabled: true\n    secret: abc\n"
            )
        );

        // The same with nothing staged: the save compares with the file itself.
        let dir = server();
        start_relayed_run(dir.path(), PAPER_GLOBAL, before);
        let planned = turn_forwarding_on(dir.path(), PAPER_GLOBAL, &Processes::default());
        assert!(!has_backup(dir.path(), PAPER_GLOBAL));
        assert!(planned.contains("proxy-protocol: false"), "{planned}");
    }

    #[test]
    fn proxy_protocol_the_user_turned_on_stays_on() {
        // BUG-152: such a server is never relayed, so nothing was rewritten.
        let text = "proxies:\n  proxy-protocol: true\n  velocity:\n    enabled: false\n";
        let dir = server();
        let path = dir.path().join(PAPER_GLOBAL);
        fs::create_dir(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        assert!(plan_server_files(dir.path(), "1.21.4", &[]).is_err());
        assert_eq!(
            read(dir.path(), PAPER_GLOBAL).content.as_deref(),
            Some(text)
        );

        turn_forwarding_on(dir.path(), PAPER_GLOBAL, &online(dir.path()));
        apply_pending_settings(dir.path());

        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            text.replace("enabled: false", "enabled: true")
        );
        assert!(!has_backup(dir.path(), PAPER_GLOBAL));
    }

    #[test]
    fn an_unreadable_relay_sidecar_leaves_the_text_as_it_is() {
        let dir = server();
        let rewritten = start_relayed_run(
            dir.path(),
            PAPER_GLOBAL,
            "proxies:\n  proxy-protocol: false\n",
        );
        fs::write(dir.path().join(".mserve-wake-relay.json"), "{ cut off").unwrap();

        assert_eq!(
            read(dir.path(), PAPER_GLOBAL).content.as_deref(),
            Some(rewritten.as_str())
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
