#[cfg(test)]
mod editor_tests;
mod player_profiles;
mod property_updates;
mod server_icon;
#[cfg(test)]
mod test_support;

use super::super::support::{
    decode_properties, encode_properties_like_file, file_read_error, file_write_error,
    is_rcon_managed, keep_managed_properties, keep_rcon_credentials, not_utf8_text_error,
    replace_file, server_key,
};
use super::super::{Deserialize, RuntimeState, Serialize, ServerRuntime};
use super::{reload_whitelist_blocking, run_blocking};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::State;

pub(in crate::app) use player_profiles::*;
pub(in crate::app) use property_updates::*;
pub(in crate::app) use server_icon::*;

type Processes = Arc<Mutex<HashMap<String, ServerRuntime>>>;

const SERVER_PROPERTIES_FILE_NAME: &str = "server.properties";
const WHITELIST_FILE_NAME: &str = "whitelist.json";

const MANAGED_CONFIG_FILE_NAMES: [&str; 11] = [
    SERVER_PROPERTIES_FILE_NAME,
    "ops.json",
    WHITELIST_FILE_NAME,
    "banned-ips.json",
    "banned-players.json",
    "bukkit.yml",
    "help.yml",
    "commands.yml",
    "spigot.yml",
    "velocity.toml",
    // BungeeCord's (and Waterfall's) main config: the Server list section edits
    // the listeners' MOTD in it.
    "config.yml",
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedConfigFileRequest {
    directory: String,
    file_name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedConfigFileWritePayload {
    directory: String,
    file_name: String,
    content: String,
    /// The text the caller read before editing it, to tell an edit from a value
    /// that only changed on disk since.
    loaded_content: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedConfigFileStatus {
    file_name: String,
    exists: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManagedConfigFileContent {
    file_name: String,
    content: String,
    /// Set when the file was saved but the running server did not reload it.
    warning: Option<String>,
}

fn normalize_managed_config_file_name(file_name: &str) -> Result<&'static str, String> {
    let normalized = file_name.trim().to_lowercase();
    if normalized.is_empty() {
        return Err("Config file name is required.".to_string());
    }

    MANAGED_CONFIG_FILE_NAMES
        .iter()
        .copied()
        .find(|candidate| *candidate == normalized)
        .ok_or_else(|| format!("Unsupported config file: {file_name}"))
}

fn resolve_managed_config_file_path(
    directory: &str,
    file_name: &str,
) -> Result<(PathBuf, &'static str), String> {
    let directory_path = PathBuf::from(directory.trim());
    if !directory_path.exists() || !directory_path.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }

    let resolved_name = normalize_managed_config_file_name(file_name)?;
    Ok((directory_path.join(resolved_name), resolved_name))
}

#[tauri::command]
pub(in crate::app) fn scan_managed_server_config_files(
    directory: String,
) -> Result<Vec<ManagedConfigFileStatus>, String> {
    let directory_path = PathBuf::from(directory.trim());
    if !directory_path.exists() || !directory_path.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }

    Ok(MANAGED_CONFIG_FILE_NAMES
        .iter()
        .map(|file_name| ManagedConfigFileStatus {
            file_name: (*file_name).to_string(),
            exists: directory_path.join(file_name).exists(),
        })
        .collect())
}

#[tauri::command]
pub(in crate::app) fn read_managed_server_config_file(
    payload: ManagedConfigFileRequest,
) -> Result<ManagedConfigFileContent, String> {
    let (file_path, file_name) =
        resolve_managed_config_file_path(&payload.directory, &payload.file_name)?;
    let bytes = fs::read(&file_path).map_err(|err| file_read_error(file_name, &err))?;
    // server.properties may be ISO-8859-1, which Minecraft reads too; the
    // other files are read as UTF-8 by the server.
    let content = if file_name == SERVER_PROPERTIES_FILE_NAME {
        decode_properties(&bytes)?.0
    } else {
        String::from_utf8(bytes).map_err(|_| not_utf8_text_error(file_name))?
    };

    Ok(ManagedConfigFileContent {
        file_name: file_name.to_string(),
        content,
        warning: None,
    })
}

/// Refuses a config file save unless the server is stopped, in the same states
/// the settings page locks its editors in (a sleeping server can wake at any
/// moment). A start claims the server under the runtime lock, so holding the
/// returned guard until the file is written keeps a start from slipping in.
fn lock_stopped_server<'a>(
    directory: &str,
    file_name: &str,
    processes: &'a Processes,
) -> Result<MutexGuard<'a, HashMap<String, ServerRuntime>>, String> {
    let guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
    if guard
        .get(&server_key(directory))
        .is_some_and(|runtime| runtime.state.is_active())
    {
        return Err(format!("Stop the server before changing {file_name}."));
    }
    Ok(guard)
}

fn write_managed_server_config_file_blocking(
    payload: ManagedConfigFileWritePayload,
    processes: &Processes,
) -> Result<ManagedConfigFileContent, String> {
    let (file_path, file_name) =
        resolve_managed_config_file_path(&payload.directory, &payload.file_name)?;
    // A running server reloads a saved whitelist (below). It ignores changes to
    // the other files, or writes its own version back over them.
    let _stopped = if file_name == WHITELIST_FILE_NAME {
        None
    } else {
        Some(lock_stopped_server(
            &payload.directory,
            file_name,
            processes,
        )?)
    };
    // While mserve manages RCON it resets those keys on every start, so an edit
    // to them keeps the file's value and says so, rather than report a save the
    // next start would undo. This also covers an editor that loaded the file
    // before a start. With RCON turned off for the server, they save as edited.
    let mut content = payload.content;
    let mut kept_warning = None;
    if file_name == SERVER_PROPERTIES_FILE_NAME && file_path.parent().is_none_or(is_rcon_managed) {
        let current = match fs::read(&file_path) {
            Ok(bytes) => decode_properties(&bytes)?.0,
            Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
            Err(err) => return Err(file_read_error(file_name, &err)),
        };
        content = keep_rcon_credentials(&current, payload.loaded_content.as_deref(), content);
        (content, kept_warning) = keep_managed_properties(&current, content);
    }
    // Save server.properties in the encoding it already has, so a Latin-1 file
    // edited here still reads the same on servers that read it as Latin-1.
    let bytes = if file_name == SERVER_PROPERTIES_FILE_NAME {
        encode_properties_like_file(&file_path, &content)?
    } else {
        content.as_bytes().to_vec()
    };
    replace_file(&file_path, &bytes).map_err(|err| file_write_error(file_name, &err))?;
    // A running server only picks up a saved whitelist when told to reload it,
    // and would otherwise write its old list back over the edit. The file is
    // saved either way, so a failed reload is a warning, not a failed save.
    let warning = if file_name == SERVER_PROPERTIES_FILE_NAME {
        kept_warning
    } else if file_name == WHITELIST_FILE_NAME {
        reload_whitelist_blocking(&payload.directory, processes)
            .err()
            .map(|err| {
                format!(
                    "{file_name} was saved, but the running server didn't reload it ({err}). Run \"whitelist reload\" in the console, or the server may write its old list back over your changes."
                )
            })
    } else {
        None
    };

    Ok(ManagedConfigFileContent {
        file_name: file_name.to_string(),
        content,
        warning,
    })
}

/// Saves a config file from the editor. Saving whitelist.json while the server
/// runs also makes the server reload it (it talks to the server, so it runs off
/// the main thread).
#[tauri::command]
pub(in crate::app) async fn write_managed_server_config_file(
    payload: ManagedConfigFileWritePayload,
    state: State<'_, RuntimeState>,
) -> Result<ManagedConfigFileContent, String> {
    let processes = state.processes.clone();
    run_blocking(move || write_managed_server_config_file_blocking(payload, &processes)).await
}

#[cfg(test)]
mod tests {
    use super::test_support::read_saved;
    use super::*;
    use crate::app::commands::new_runtime;
    use crate::app::support::testkit::{FakeMinecraftServer, FakeServerConfig};
    use crate::app::support::{RconSession, StdinHandle};
    use crate::app::{LifecycleState, RconConfig, RuntimeServerConfig};
    use std::path::Path;

    const WHITELIST_RELOAD: &str = "whitelist reload";

    fn save_empty_list(
        directory: &Path,
        file_name: &str,
        processes: &Processes,
    ) -> Result<ManagedConfigFileContent, String> {
        write_managed_server_config_file_blocking(
            ManagedConfigFileWritePayload {
                directory: directory.to_string_lossy().to_string(),
                file_name: file_name.to_string(),
                content: "[]".to_string(),
                loaded_content: None,
            },
            processes,
        )
    }

    /// A runtime map tracking the server in `directory` in `state`.
    fn tracked(
        directory: &Path,
        state: LifecycleState,
        rcon: Option<RconConfig>,
        stdin: Option<StdinHandle>,
    ) -> Processes {
        let directory = directory.to_string_lossy().to_string();
        let key = server_key(&directory);
        let mut runtime = new_runtime(
            directory,
            &key,
            &RuntimeServerConfig::default(),
            "127.0.0.1".to_string(),
            25565,
            1,
            state,
        );
        runtime.rcon = rcon.map(|config| RconSession::new("127.0.0.1", config));
        runtime.stdin = stdin;
        Arc::new(Mutex::new(HashMap::from([(key, runtime)])))
    }

    fn fake_rcon(server: &FakeMinecraftServer) -> RconConfig {
        RconConfig {
            port: server.rcon_port.unwrap(),
            password: "secret".to_string(),
        }
    }

    #[test]
    fn saving_the_whitelist_of_a_running_server_reloads_it_through_the_console() {
        // `sort` prints the lines it read once its stdin closes, on Windows and
        // Linux alike: a stand-in for the server console.
        let mut console = std::process::Command::new("sort")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let stdin: StdinHandle = Arc::new(Mutex::new(console.stdin.take().unwrap()));
        let dir = tempfile::tempdir().unwrap();
        let processes = tracked(dir.path(), LifecycleState::Online, None, Some(stdin));

        save_empty_list(dir.path(), "whitelist.json", &processes).unwrap();

        // Dropping the runtime closes the console's stdin.
        processes.lock().unwrap().clear();
        let output = console.wait_with_output().unwrap();
        assert_eq!(read_saved(dir.path(), "whitelist.json"), "[]");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            WHITELIST_RELOAD
        );
    }

    #[test]
    fn saving_the_whitelist_of_an_external_server_reloads_it_over_rcon() {
        let server = FakeMinecraftServer::start(FakeServerConfig::default());
        let dir = tempfile::tempdir().unwrap();
        let processes = tracked(
            dir.path(),
            LifecycleState::RunningExternal,
            Some(fake_rcon(&server)),
            None,
        );

        let saved = save_empty_list(dir.path(), "whitelist.json", &processes).unwrap();

        assert_eq!(saved.warning, None);
        assert_eq!(read_saved(dir.path(), "whitelist.json"), "[]");
        assert_eq!(
            *server.rcon_commands.lock().unwrap(),
            vec![WHITELIST_RELOAD]
        );
    }

    #[test]
    fn a_server_that_does_not_know_the_reload_command_gets_a_warning() {
        let server = FakeMinecraftServer::start(FakeServerConfig {
            commands: vec![(
                WHITELIST_RELOAD.to_string(),
                "Unknown or incomplete command, see below for error".to_string(),
            )],
            ..FakeServerConfig::default()
        });
        let dir = tempfile::tempdir().unwrap();
        let processes = tracked(
            dir.path(),
            LifecycleState::Online,
            Some(fake_rcon(&server)),
            None,
        );

        let saved = save_empty_list(dir.path(), "whitelist.json", &processes).unwrap();

        assert!(saved.warning.is_some());
    }

    #[test]
    fn a_whitelist_the_running_server_could_not_reload_is_saved_and_reported() {
        let dir = tempfile::tempdir().unwrap();
        // Running, but with neither a console nor RCON to reach it.
        let processes = tracked(dir.path(), LifecycleState::RunningExternal, None, None);

        let saved = save_empty_list(dir.path(), "whitelist.json", &processes).unwrap();

        let warning = saved.warning.unwrap();
        assert!(warning.contains("whitelist reload"), "{warning}");
        assert_eq!(read_saved(dir.path(), "whitelist.json"), "[]");
    }

    #[test]
    fn saving_sends_nothing_when_the_server_is_down_or_the_file_is_not_the_whitelist() {
        let server = FakeMinecraftServer::start(FakeServerConfig::default());
        let dir = tempfile::tempdir().unwrap();

        // Not tracked, or sleeping: no JVM holds the list, it reads the file on boot.
        save_empty_list(dir.path(), "whitelist.json", &Processes::default()).unwrap();
        let sleeping = tracked(
            dir.path(),
            LifecycleState::Sleeping,
            Some(fake_rcon(&server)),
            None,
        );
        save_empty_list(dir.path(), "whitelist.json", &sleeping).unwrap();
        // Only the whitelist has a reload command, so ops.json is refused.
        let online = tracked(
            dir.path(),
            LifecycleState::Online,
            Some(fake_rcon(&server)),
            None,
        );
        save_empty_list(dir.path(), "ops.json", &online).unwrap_err();

        assert!(server.rcon_commands.lock().unwrap().is_empty());
    }

    #[test]
    fn a_running_server_refuses_every_config_file_but_the_whitelist() {
        let dir = tempfile::tempdir().unwrap();
        let locked_files = MANAGED_CONFIG_FILE_NAMES
            .into_iter()
            .filter(|file_name| *file_name != WHITELIST_FILE_NAME);
        for file_name in locked_files {
            let path = dir.path().join(file_name);
            // The states the settings page locks the editors in.
            for state in [
                LifecycleState::Starting,
                LifecycleState::Online,
                LifecycleState::Stopping,
                LifecycleState::RunningExternal,
                LifecycleState::Sleeping,
            ] {
                std::fs::write(&path, "before").unwrap();
                let processes = tracked(dir.path(), state, None, None);

                let Err(err) = save_empty_list(dir.path(), file_name, &processes) else {
                    panic!("{file_name} was saved while {state:?}");
                };

                assert_eq!(err, format!("Stop the server before changing {file_name}."));
                assert_eq!(read_saved(dir.path(), file_name), "before");
            }
            for state in [LifecycleState::Offline, LifecycleState::Crashed] {
                let processes = tracked(dir.path(), state, None, None);
                save_empty_list(dir.path(), file_name, &processes).unwrap();
            }
        }
    }

    #[test]
    fn a_save_never_writes_into_the_existing_file() {
        for file_name in MANAGED_CONFIG_FILE_NAMES {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(file_name);
            std::fs::write(&path, "before").unwrap();
            // A second name for the same file shows what happens to its contents:
            // an in-place write, which a crash can cut off, would change it too.
            std::fs::hard_link(&path, dir.path().join("original")).unwrap();

            save_empty_list(dir.path(), file_name, &Processes::default()).unwrap();

            assert_eq!(read_saved(dir.path(), file_name), "[]");
            assert_eq!(read_saved(dir.path(), "original"), "before", "{file_name}");
        }
    }
}
