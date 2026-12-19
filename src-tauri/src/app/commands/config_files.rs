#[cfg(test)]
mod editor_tests;
mod player_profiles;
mod property_updates;
mod server_icon;
#[cfg(test)]
mod test_support;

use super::super::support::{
    decode_properties, encode_properties_like_file, file_read_error, file_write_error,
    keep_managed_properties, keep_rcon_credentials, not_utf8_text_error, read_pending_settings,
    replace_file, server_key, update_pending_settings, with_properties,
};
use super::super::{Deserialize, RuntimeState, Serialize, ServerRuntime};
use super::{
    apply_pending_before_save, jvm_running, rcon_managed_after_pending, reload_whitelist_blocking,
    run_blocking,
};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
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
    /// The server's JVM was running, so the change was staged for its next
    /// start (server.properties only). `content` then has it applied.
    staged: bool,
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
        let text = decode_properties(&bytes)?.0;
        // The editors show the values that apply on the next start.
        match file_path.parent().map(read_pending_settings) {
            Some(Ok(pending)) => with_properties(&text, &pending.property_updates()),
            _ => text,
        }
    } else {
        String::from_utf8(bytes).map_err(|_| not_utf8_text_error(file_name))?
    };

    Ok(ManagedConfigFileContent {
        file_name: file_name.to_string(),
        content,
        warning: None,
        staged: false,
    })
}

type ProcessesGuard<'a> = MutexGuard<'a, HashMap<String, ServerRuntime>>;

/// Refuses a config file save unless the server is stopped, in the same states
/// the settings page locks its editors in (a sleeping server can wake at any
/// moment). A start claims the server under the runtime lock, so holding the
/// returned guard until the file is written keeps a start from slipping in.
fn lock_stopped_server<'a>(
    directory: &str,
    file_name: &str,
    processes: &'a Processes,
) -> Result<ProcessesGuard<'a>, String> {
    let guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
    if guard
        .get(&server_key(directory))
        .is_some_and(|runtime| runtime.state.is_active())
    {
        return Err(format!("Stop the server before changing {file_name}."));
    }
    Ok(guard)
}

/// How a server.properties save lands: staged while the server's JVM runs,
/// written otherwise (also while it sleeps: a wake reads the file only after
/// the save, which holds the returned guard until the file is written).
pub(super) enum PropertiesSave<'a> {
    Stage,
    Write(ProcessesGuard<'a>),
}

pub(super) fn lock_properties_save<'a>(
    directory: &str,
    processes: &'a Processes,
) -> Result<PropertiesSave<'a>, String> {
    let mut guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
    let runtime = guard.get_mut(&server_key(directory));
    if runtime.is_some_and(jvm_running) {
        return Ok(PropertiesSave::Stage);
    }
    Ok(PropertiesSave::Write(guard))
}

/// The decoded server.properties in `file_path` (empty when there is none yet).
pub(super) fn read_current_properties(file_path: &Path) -> Result<String, String> {
    match fs::read(file_path) {
        Ok(bytes) => Ok(decode_properties(&bytes)?.0),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(err) => Err(file_read_error(SERVER_PROPERTIES_FILE_NAME, &err)),
    }
}

/// While mserve manages RCON it resets those keys on every start, so an edit
/// to them keeps the file's value and says so, rather than report a save the
/// next start would undo. This also covers an editor that loaded the file
/// before a start. With RCON turned off for the server, they save as edited.
fn keep_mserve_rcon_keys(
    directory: &Path,
    current: &str,
    loaded: Option<&str>,
    content: String,
) -> (String, Option<String>) {
    if !rcon_managed_after_pending(directory) {
        return (content, None);
    }
    let content = keep_rcon_credentials(current, loaded, content);
    keep_managed_properties(current, content)
}

/// Stages a whole edited server.properties for the next start: the keys the
/// user changed since the editor loaded it, merged into the file key by key
/// when the server starts.
fn stage_server_properties_text(
    file_path: &Path,
    content: String,
    loaded: Option<&str>,
) -> Result<ManagedConfigFileContent, String> {
    let directory = file_path.parent().unwrap_or(Path::new("."));
    let current = read_current_properties(file_path)?;
    let (content, mut warning) = keep_mserve_rcon_keys(directory, &current, loaded, content);
    let (removed, pending) = update_pending_settings(directory, |pending| {
        Ok(pending.stage_properties_text(&current, loaded, &content))
    })?;
    if !removed.is_empty() {
        let note = format!(
            "Removing {} can only be saved while the server is stopped, so it stays in the file.",
            removed.join(", ")
        );
        warning = Some(match warning {
            Some(kept) => format!("{kept} {note}"),
            None => note,
        });
    }
    Ok(ManagedConfigFileContent {
        file_name: SERVER_PROPERTIES_FILE_NAME.to_string(),
        content: with_properties(&current, &pending.property_updates()),
        warning,
        staged: true,
    })
}

fn write_managed_server_config_file_blocking(
    payload: ManagedConfigFileWritePayload,
    processes: &Processes,
    app: Option<&tauri::AppHandle>,
) -> Result<ManagedConfigFileContent, String> {
    let (file_path, file_name) =
        resolve_managed_config_file_path(&payload.directory, &payload.file_name)?;
    // A running server reloads a saved whitelist (below), and a server.properties
    // edit is staged for its next start. It ignores changes to the other files,
    // or writes its own version back over them.
    let _stopped = if file_name == WHITELIST_FILE_NAME {
        None
    } else if file_name == SERVER_PROPERTIES_FILE_NAME {
        match lock_properties_save(&payload.directory, processes)? {
            PropertiesSave::Stage => {
                return stage_server_properties_text(
                    &file_path,
                    payload.content,
                    payload.loaded_content.as_deref(),
                );
            }
            PropertiesSave::Write(guard) => {
                apply_pending_before_save(app, &payload.directory);
                Some(guard)
            }
        }
    } else {
        Some(lock_stopped_server(
            &payload.directory,
            file_name,
            processes,
        )?)
    };
    let mut content = payload.content;
    let mut kept_warning = None;
    if file_name == SERVER_PROPERTIES_FILE_NAME {
        let current = read_current_properties(&file_path)?;
        let directory = file_path.parent().unwrap_or(Path::new("."));
        (content, kept_warning) = keep_mserve_rcon_keys(
            directory,
            &current,
            payload.loaded_content.as_deref(),
            content,
        );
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
        staged: false,
    })
}

/// Saves a config file from the editor. Saving whitelist.json while the server
/// runs also makes the server reload it (it talks to the server, so it runs off
/// the main thread).
#[tauri::command]
pub(in crate::app) async fn write_managed_server_config_file(
    payload: ManagedConfigFileWritePayload,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<ManagedConfigFileContent, String> {
    let processes = state.processes.clone();
    run_blocking(move || write_managed_server_config_file_blocking(payload, &processes, Some(&app)))
        .await
}

#[cfg(test)]
mod tests {
    use super::test_support::read_saved;
    use super::*;
    use crate::app::commands::new_runtime;
    use crate::app::support::testkit::{FakeMinecraftServer, FakeServerConfig};
    use crate::app::support::{RconSession, StdinHandle};
    use crate::app::{LifecycleState, RconConfig, RuntimeServerConfig};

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
            None,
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
    fn a_running_server_refuses_every_config_file_but_the_whitelist_and_properties() {
        let dir = tempfile::tempdir().unwrap();
        let locked_files = MANAGED_CONFIG_FILE_NAMES.into_iter().filter(|file_name| {
            *file_name != WHITELIST_FILE_NAME && *file_name != SERVER_PROPERTIES_FILE_NAME
        });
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

    fn save_properties(
        directory: &Path,
        content: &str,
        processes: &Processes,
    ) -> ManagedConfigFileContent {
        write_managed_server_config_file_blocking(
            ManagedConfigFileWritePayload {
                directory: directory.to_string_lossy().to_string(),
                file_name: SERVER_PROPERTIES_FILE_NAME.to_string(),
                content: content.to_string(),
                loaded_content: None,
            },
            processes,
            None,
        )
        .unwrap()
    }

    fn read_properties_editor(directory: &Path) -> String {
        read_managed_server_config_file(super::test_support::managed_request(
            directory,
            SERVER_PROPERTIES_FILE_NAME,
        ))
        .unwrap()
        .content
    }

    #[test]
    fn server_properties_saved_while_the_jvm_runs_are_staged_for_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("mserve.json"), r#"{"rcon_enabled": false}"#).unwrap();
        let before = "motd=Old\nmax-players=20\n";
        std::fs::write(dir.path().join(SERVER_PROPERTIES_FILE_NAME), before).unwrap();
        for state in [
            LifecycleState::Starting,
            LifecycleState::Online,
            LifecycleState::Stopping,
            LifecycleState::RunningExternal,
        ] {
            let processes = tracked(dir.path(), state, None, None);
            let saved = save_properties(dir.path(), "motd=New\nmax-players=20\n", &processes);

            assert!(saved.staged, "{state:?}");
            assert_eq!(saved.content, "motd=New\nmax-players=20\n");
            assert_eq!(read_saved(dir.path(), SERVER_PROPERTIES_FILE_NAME), before);
            // The editor shows the value that applies on the next start.
            assert_eq!(
                read_properties_editor(dir.path()),
                "motd=New\nmax-players=20\n"
            );
            let pending = read_pending_settings(dir.path()).unwrap();
            assert_eq!(pending.property_updates(), [("motd", "New".to_string())]);

            // Putting the value back unstages it.
            save_properties(dir.path(), before, &processes);
            assert!(read_pending_settings(dir.path()).unwrap().is_empty());
        }
    }

    #[test]
    fn a_save_with_no_jvm_writes_server_properties_over_the_pending_values() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("mserve.json"), r#"{"rcon_enabled": false}"#).unwrap();
        std::fs::write(
            dir.path().join(SERVER_PROPERTIES_FILE_NAME),
            "motd=Old\npvp=true\n",
        )
        .unwrap();
        let online = tracked(dir.path(), LifecycleState::Online, None, None);
        save_properties(dir.path(), "motd=Staged\npvp=true\n", &online);

        // Asleep, the JVM is gone: the save writes, and what was pending applies first.
        let sleeping = tracked(dir.path(), LifecycleState::Sleeping, None, None);
        let saved = save_properties(dir.path(), "motd=Staged\npvp=false\n", &sleeping);

        assert!(!saved.staged);
        assert_eq!(
            read_saved(dir.path(), SERVER_PROPERTIES_FILE_NAME),
            "motd=Staged\npvp=false\n"
        );
        assert!(read_pending_settings(dir.path()).unwrap().is_empty());
    }

    #[test]
    fn a_staged_server_properties_keeps_the_rcon_keys_mserve_manages() {
        let dir = tempfile::tempdir().unwrap();
        let before = "enable-rcon=true\nrcon.password=secret\nmotd=x\n";
        std::fs::write(dir.path().join(SERVER_PROPERTIES_FILE_NAME), before).unwrap();
        let online = tracked(dir.path(), LifecycleState::Online, None, None);

        let saved = save_properties(
            dir.path(),
            "enable-rcon=false\nrcon.password=secret\nmotd=y\n",
            &online,
        );

        assert!(saved.staged);
        assert!(saved.warning.unwrap().contains("enable-rcon=true"));
        let pending = read_pending_settings(dir.path()).unwrap();
        assert_eq!(pending.property_updates(), [("motd", "y".to_string())]);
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
