use super::super::support::{
    apply_properties, check_managed_property, decode_properties, encode_properties_like_file,
    file_read_error, file_write_error, is_rcon_managed, keep_managed_properties,
    keep_rcon_credentials, not_utf8_text_error, replace_file, server_key,
};
use super::super::{Deserialize, RuntimeState, Serialize, ServerRuntime};
use super::{reload_whitelist_blocking, run_blocking};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::State;
use tauri::ipc::Response;

type Processes = Arc<Mutex<HashMap<String, ServerRuntime>>>;

const SERVER_PROPERTIES_FILE_NAME: &str = "server.properties";
const WHITELIST_FILE_NAME: &str = "whitelist.json";

const MANAGED_CONFIG_FILE_NAMES: [&str; 10] = [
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

/// Keys the security audit / featured-property editor is allowed to write via
/// `apply_server_properties`. Restricting the set keeps this targeted command
/// from becoming a general-purpose arbitrary-key writer. `broadcast-rcon-to-ops`
/// is mserve-managed: only the value mserve sets (`false`) is accepted.
const APPLY_ALLOWED_KEYS: [&str; 18] = [
    "online-mode",
    "white-list",
    "enforce-whitelist",
    "enforce-secure-profile",
    "rate-limit",
    "prevent-proxy-connections",
    "spawn-protection",
    "network-compression-threshold",
    "broadcast-rcon-to-ops",
    "hide-online-players",
    "max-players",
    "view-distance",
    "simulation-distance",
    "difficulty",
    "gamemode",
    "motd",
    "pvp",
    "allow-flight",
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PropertyUpdate {
    key: String,
    value: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApplyServerPropertiesPayload {
    directory: String,
    updates: Vec<PropertyUpdate>,
}

/// Idempotently applies a set of `server.properties` key/value pairs, preserving
/// comments and ordering (unlike a whole-file rewrite). Only allow-listed keys
/// are accepted. Used by the security audit's one-click hardening fixes.
#[tauri::command]
pub(in crate::app) fn apply_server_properties(
    payload: ApplyServerPropertiesPayload,
) -> Result<(), String> {
    let directory_path = PathBuf::from(payload.directory.trim());
    if !directory_path.exists() || !directory_path.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }
    if payload.updates.is_empty() {
        return Ok(());
    }

    let rcon_managed = is_rcon_managed(&directory_path);
    let mut normalized: Vec<(&'static str, String)> = Vec::with_capacity(payload.updates.len());
    for update in &payload.updates {
        let key = update.key.trim().to_lowercase();
        if rcon_managed {
            check_managed_property(&key, &update.value)?;
        }
        let allowed = APPLY_ALLOWED_KEYS
            .iter()
            .copied()
            .find(|candidate| *candidate == key)
            .ok_or_else(|| format!("Property '{}' cannot be changed here.", update.key))?;
        normalized.push((allowed, update.value.trim().to_string()));
    }

    apply_properties(&directory_path, &normalized)
}

const SERVER_ICON_FILE_NAME: &str = "server-icon.png";
/// Minecraft only shows a `server-icon.png` that is exactly 64×64.
const SERVER_ICON_SIZE: u32 = 64;
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
/// A 64×64 RGBA image is 16 KiB raw, so a real icon PNG is far below this.
const MAX_SERVER_ICON_BYTES: usize = 256 * 1024;

/// Width and height from a PNG's IHDR chunk, which must directly follow the
/// signature. `None` when the bytes aren't a PNG.
fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || bytes[..8] != PNG_SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let read_u32 = |offset: usize| {
        bytes[offset..offset + 4]
            .try_into()
            .ok()
            .map(u32::from_be_bytes)
    };
    if read_u32(8)? != 13 {
        return None;
    }
    Some((read_u32(16)?, read_u32(20)?))
}

fn validate_server_icon(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > MAX_SERVER_ICON_BYTES {
        return Err("The server icon file is too large.".to_string());
    }
    match png_dimensions(bytes) {
        None => Err("The server icon must be a PNG image.".to_string()),
        Some((SERVER_ICON_SIZE, SERVER_ICON_SIZE)) => Ok(()),
        Some((width, height)) => Err(format!(
            "The server icon must be {SERVER_ICON_SIZE}×{SERVER_ICON_SIZE} pixels (got {width}×{height})."
        )),
    }
}

fn existing_server_directory(directory: &str) -> Result<PathBuf, String> {
    let directory_path = PathBuf::from(directory.trim());
    if !directory_path.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }
    Ok(directory_path)
}

/// Writes `server-icon.png` (the icon shown in the multiplayer list). The
/// frontend crops and scales the picked image; this only accepts a 64×64 PNG.
/// The file is staged next to the target and renamed over the old icon, so a
/// failed write never leaves a half-written icon behind.
#[tauri::command]
pub(in crate::app) fn set_server_icon(directory: String, png_bytes: Vec<u8>) -> Result<(), String> {
    let directory_path = existing_server_directory(&directory)?;
    validate_server_icon(&png_bytes)?;

    let target = directory_path.join(SERVER_ICON_FILE_NAME);
    let staging = directory_path.join(format!("{SERVER_ICON_FILE_NAME}.tmp"));
    fs::write(&staging, &png_bytes)
        .map_err(|err| format!("Could not save the server icon: {err}"))?;
    fs::rename(&staging, &target).map_err(|err| {
        let _ = fs::remove_file(&staging);
        format!("Could not save the server icon: {err}")
    })
}

/// The current `server-icon.png` as a `data:image/png;base64,…` URL, or `None`
/// when the server has no icon (or the file isn't a PNG mserve can show).
#[tauri::command]
pub(in crate::app) fn get_server_icon(directory: String) -> Result<Option<String>, String> {
    use base64::Engine as _;

    let directory_path = existing_server_directory(&directory)?;
    let path = directory_path.join(SERVER_ICON_FILE_NAME);
    let Ok(metadata) = fs::metadata(&path) else {
        return Ok(None);
    };
    if !metadata.is_file() || metadata.len() > MAX_SERVER_ICON_BYTES as u64 {
        return Ok(None);
    }
    let bytes = fs::read(&path).map_err(|err| err.to_string())?;
    if png_dimensions(&bytes).is_none() {
        return Ok(None);
    }
    let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok(Some(format!("data:image/png;base64,{encoded}")))
}

/// Image types the icon picker accepts; the webview decodes them.
const SERVER_ICON_SOURCE_EXTENSIONS: [&str; 7] =
    ["png", "jpg", "jpeg", "webp", "gif", "bmp", "ico"];
/// Photos straight off a camera fit; anything bigger is not an icon source.
const MAX_SERVER_ICON_SOURCE_BYTES: u64 = 64 * 1024 * 1024;

fn validate_server_icon_source(path: &Path, size: u64) -> Result<(), String> {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !SERVER_ICON_SOURCE_EXTENSIONS.contains(&extension.as_str()) {
        return Err("Pick a PNG, JPG, WebP, GIF, BMP or ICO image.".to_string());
    }
    if size > MAX_SERVER_ICON_SOURCE_BYTES {
        return Err("This image is too large. Pick one under 64 MB.".to_string());
    }
    Ok(())
}

/// Reads an image the user picked or dropped for the server icon, so the
/// webview can crop and scale it (a native drop only hands the frontend a
/// path). Returned as raw bytes, which reach JS as an `ArrayBuffer` instead of
/// a JSON number array. Only image extensions are read.
#[tauri::command]
pub(in crate::app) async fn read_server_icon_source(path: String) -> Result<Response, String> {
    run_blocking(move || {
        let path = PathBuf::from(path.trim());
        let metadata = fs::metadata(&path).map_err(|_| "Could not open that image.".to_string())?;
        if !metadata.is_file() {
            return Err("Could not open that image.".to_string());
        }
        validate_server_icon_source(&path, metadata.len())?;
        let bytes = fs::read(&path).map_err(|err| format!("Could not read that image: {err}"))?;
        Ok(Response::new(bytes))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::super::new_runtime;
    use super::*;
    use crate::app::support::StdinHandle;
    use crate::app::support::testkit::{FakeMinecraftServer, FakeServerConfig};
    use crate::app::{LifecycleState, RconConfig, RuntimeServerConfig};

    #[test]
    fn icon_source_accepts_common_image_types_only() {
        assert!(validate_server_icon_source(Path::new("a/photo.JPG"), 10).is_ok());
        assert!(validate_server_icon_source(Path::new("favicon.ico"), 10).is_ok());
        assert!(validate_server_icon_source(Path::new("notes.txt"), 10).is_err());
        assert!(validate_server_icon_source(Path::new("no-extension"), 10).is_err());
        assert!(
            validate_server_icon_source(Path::new("huge.png"), MAX_SERVER_ICON_SOURCE_BYTES + 1)
                .is_err()
        );
    }

    /// A minimal PNG header (signature + IHDR) for the given size. Enough for
    /// the validator, which only reads the IHDR dimensions.
    fn png_header(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = PNG_SIGNATURE.to_vec();
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        bytes
    }

    #[test]
    fn icon_validation_accepts_only_a_64_square_png() {
        assert!(validate_server_icon(&png_header(64, 64)).is_ok());
        assert!(
            validate_server_icon(&png_header(128, 128))
                .unwrap_err()
                .contains("128×128")
        );
        assert!(validate_server_icon(b"GIF89a not a png at all......").is_err());
        assert!(validate_server_icon(&[]).is_err());
        let mut huge = png_header(64, 64);
        huge.resize(MAX_SERVER_ICON_BYTES + 1, 0);
        assert!(validate_server_icon(&huge).is_err());
    }

    #[test]
    fn icon_round_trips_as_a_data_url() {
        let dir = tempfile::tempdir().unwrap();
        let directory = dir.path().to_string_lossy().to_string();
        assert_eq!(get_server_icon(directory.clone()).unwrap(), None);

        let png = png_header(64, 64);
        set_server_icon(directory.clone(), png.clone()).unwrap();
        assert_eq!(
            std::fs::read(dir.path().join("server-icon.png")).unwrap(),
            png
        );
        assert!(!dir.path().join("server-icon.png.tmp").exists());

        let url = get_server_icon(directory.clone()).unwrap().unwrap();
        assert!(url.starts_with("data:image/png;base64,iVBORw0KGgo"));

        // A rejected icon leaves the previous one in place.
        assert!(set_server_icon(directory, png_header(32, 32)).is_err());
        assert_eq!(
            std::fs::read(dir.path().join("server-icon.png")).unwrap(),
            png
        );
    }

    #[test]
    fn get_icon_ignores_a_file_that_is_not_a_png() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("server-icon.png"), b"not a png").unwrap();
        assert_eq!(
            get_server_icon(dir.path().to_string_lossy().to_string()).unwrap(),
            None
        );
    }

    #[test]
    fn apply_rejects_keys_outside_the_allowlist() {
        let dir = tempfile::tempdir().unwrap();
        let payload = ApplyServerPropertiesPayload {
            directory: dir.path().to_string_lossy().to_string(),
            updates: vec![PropertyUpdate {
                key: "rcon.password".to_string(),
                value: "hunter2".to_string(),
            }],
        };
        assert!(apply_server_properties(payload).is_err());
    }

    #[test]
    fn apply_preserves_comments_and_other_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.properties");
        std::fs::write(
            &path,
            "# a comment\nmotd=Hello\nonline-mode=false\nlevel-name=world\n",
        )
        .unwrap();

        apply_server_properties(ApplyServerPropertiesPayload {
            directory: dir.path().to_string_lossy().to_string(),
            updates: vec![
                PropertyUpdate {
                    key: "online-mode".to_string(),
                    value: "true".to_string(),
                },
                PropertyUpdate {
                    key: "white-list".to_string(),
                    value: "true".to_string(),
                },
            ],
        })
        .unwrap();

        let result = std::fs::read_to_string(&path).unwrap();
        assert!(result.contains("# a comment"));
        assert!(result.contains("online-mode=true"));
        assert!(result.contains("level-name=world"));
        assert!(result.contains("white-list=true"));
        // The pre-existing motd line is untouched.
        assert!(result.contains("motd=Hello"));
    }

    fn managed_request(directory: &Path, file_name: &str) -> ManagedConfigFileRequest {
        ManagedConfigFileRequest {
            directory: directory.to_string_lossy().to_string(),
            file_name: file_name.to_string(),
        }
    }

    #[test]
    fn apply_edits_a_latin1_file_without_touching_other_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.properties");
        // ISO-8859-1 bytes (0xE9 = e-acute) are not valid UTF-8.
        std::fs::write(&path, b"level-name=Caf\xe9\nonline-mode=false\n").unwrap();

        apply_server_properties(ApplyServerPropertiesPayload {
            directory: dir.path().to_string_lossy().to_string(),
            updates: vec![PropertyUpdate {
                key: "online-mode".to_string(),
                value: "true".to_string(),
            }],
        })
        .unwrap();

        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"level-name=Caf\xe9\nonline-mode=true\n"
        );
    }

    #[test]
    fn the_editor_round_trips_a_latin1_server_properties() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.properties");
        std::fs::write(&path, b"level-name=Caf\xe9\nmotd=x\n").unwrap();

        let read =
            read_managed_server_config_file(managed_request(dir.path(), "server.properties"))
                .unwrap();
        assert_eq!(read.content, "level-name=Caf\u{e9}\nmotd=x\n");

        write_managed_server_config_file_blocking(
            ManagedConfigFileWritePayload {
                directory: dir.path().to_string_lossy().to_string(),
                file_name: "server.properties".to_string(),
                content: read.content.replace("motd=x", "motd=y"),
                loaded_content: None,
            },
            &Processes::default(),
        )
        .unwrap();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"level-name=Caf\xe9\nmotd=y\n"
        );
    }

    #[test]
    fn the_editor_refuses_a_utf16_server_properties() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("server.properties"),
            [0xFF, 0xFE, b'a', 0, b'=', 0, b'1', 0],
        )
        .unwrap();
        let err = read_managed_server_config_file(managed_request(dir.path(), "server.properties"))
            .unwrap_err();
        assert!(err.contains("UTF-16"), "{err}");
    }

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
        runtime.rcon = rcon;
        runtime.stdin = stdin;
        Arc::new(Mutex::new(HashMap::from([(key, runtime)])))
    }

    fn fake_rcon(server: &FakeMinecraftServer) -> RconConfig {
        RconConfig {
            port: server.rcon_port.unwrap(),
            password: "secret".to_string(),
        }
    }

    fn read_saved(directory: &Path, file_name: &str) -> String {
        std::fs::read_to_string(directory.join(file_name)).unwrap()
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

    fn save_server_properties(directory: &Path, content: &str) -> ManagedConfigFileContent {
        save_loaded_server_properties(directory, None, content)
    }

    fn save_loaded_server_properties(
        directory: &Path,
        loaded: Option<&str>,
        content: &str,
    ) -> ManagedConfigFileContent {
        write_managed_server_config_file_blocking(
            ManagedConfigFileWritePayload {
                directory: directory.to_string_lossy().to_string(),
                file_name: "server.properties".to_string(),
                content: content.to_string(),
                loaded_content: loaded.map(str::to_string),
            },
            &Processes::default(),
        )
        .unwrap()
    }

    #[test]
    fn the_editor_keeps_the_rcon_keys_mserve_forces_on_start_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let provisioned = "enable-rcon=true\nbroadcast-rcon-to-ops=false\nmotd=x\n";

        for (edited, kept) in [
            (
                "enable-rcon=false\nbroadcast-rcon-to-ops=false\nmotd=y\n",
                "enable-rcon=true",
            ),
            (
                "enable-rcon=true\nbroadcast-rcon-to-ops=true\nmotd=y\n",
                "broadcast-rcon-to-ops=false",
            ),
            // A repeated key: Minecraft reads the last one.
            (
                "enable-rcon=true\nbroadcast-rcon-to-ops=false\nmotd=y\nenable-rcon=false\n",
                "enable-rcon=true",
            ),
        ] {
            std::fs::write(dir.path().join("server.properties"), provisioned).unwrap();
            let saved = save_server_properties(dir.path(), edited);

            let warning = saved.warning.unwrap();
            assert!(warning.contains(kept), "{warning}");
            assert!(warning.contains("mserve manages RCON"), "{warning}");
            // The other edit is saved, the managed keys keep mserve's values,
            // and the editor gets back exactly what was written.
            let on_disk = read_saved(dir.path(), "server.properties");
            assert_eq!(saved.content, on_disk);
            assert!(on_disk.contains("motd=y"), "{on_disk}");
            assert!(!on_disk.contains("enable-rcon=false"), "{on_disk}");
            assert!(!on_disk.contains("broadcast-rcon-to-ops=true"), "{on_disk}");
        }

        // A key the save drops is put back.
        std::fs::write(dir.path().join("server.properties"), provisioned).unwrap();
        let saved = save_server_properties(dir.path(), "broadcast-rcon-to-ops=false\nmotd=y\n");
        assert!(saved.warning.is_some());
        assert_eq!(
            read_saved(dir.path(), "server.properties"),
            "broadcast-rcon-to-ops=false\nmotd=y\nenable-rcon=true\n"
        );

        // Leaving them alone saves without a warning.
        let saved = save_server_properties(
            dir.path(),
            "enable-rcon=true\nbroadcast-rcon-to-ops=false\nmotd=z\n",
        );
        assert_eq!(saved.warning, None);
    }

    #[test]
    fn a_save_keeps_the_rcon_port_and_password_set_since_the_editor_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let provisioned = "enable-rcon=true\nrcon.port=25580\nrcon.password=new\nmotd=x\n";

        for (loaded, edited) in [
            // Loaded before the first start: no port or password yet.
            ("motd=x\n", "enable-rcon=true\nmotd=y\n"),
            // Loaded with values a later start replaced.
            (
                "enable-rcon=true\nrcon.port=25575\nrcon.password=old\nmotd=x\n",
                "enable-rcon=true\nrcon.port=25575\nrcon.password=old\nmotd=y\n",
            ),
        ] {
            std::fs::write(dir.path().join("server.properties"), provisioned).unwrap();

            let saved = save_loaded_server_properties(dir.path(), Some(loaded), edited);

            let on_disk = read_saved(dir.path(), "server.properties");
            assert_eq!(saved.content, on_disk);
            for line in ["rcon.port=25580", "rcon.password=new", "motd=y"] {
                assert!(on_disk.lines().any(|found| found == line), "{on_disk}");
            }
            assert!(!on_disk.contains("old"), "{on_disk}");
        }
    }

    #[test]
    fn a_save_writes_an_rcon_port_or_password_the_user_edited() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = "enable-rcon=true\nrcon.port=25575\nrcon.password=old\n";
        std::fs::write(dir.path().join("server.properties"), loaded).unwrap();

        let edited = "enable-rcon=true\nrcon.port=25599\nrcon.password=mine\n";
        save_loaded_server_properties(dir.path(), Some(loaded), edited);

        assert_eq!(read_saved(dir.path(), "server.properties"), edited);
    }

    #[test]
    fn the_editor_saves_a_file_mserve_has_not_provisioned_yet() {
        let dir = tempfile::tempdir().unwrap();
        // An imported server that was never started by mserve.
        let imported = "enable-rcon=false\nbroadcast-rcon-to-ops=true\nmotd=x\n";
        std::fs::write(dir.path().join("server.properties"), imported).unwrap();

        let saved = save_server_properties(
            dir.path(),
            "enable-rcon=false\nbroadcast-rcon-to-ops=true\nmotd=y\n",
        );
        assert_eq!(saved.warning, None);
        // Moving a key to the value mserve sets anyway is fine too.
        let saved = save_server_properties(
            dir.path(),
            "enable-rcon=true\nbroadcast-rcon-to-ops=false\nmotd=y\n",
        );
        assert_eq!(saved.warning, None);
        assert_eq!(
            read_saved(dir.path(), "server.properties"),
            "enable-rcon=true\nbroadcast-rcon-to-ops=false\nmotd=y\n"
        );
    }

    #[test]
    fn with_rcon_turned_off_the_rcon_keys_save_as_edited() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("mserve.json"), r#"{"rcon_enabled": false}"#).unwrap();
        std::fs::write(
            dir.path().join("server.properties"),
            "enable-rcon=true\nbroadcast-rcon-to-ops=false\nmotd=x\n",
        )
        .unwrap();

        let edited = "enable-rcon=false\nbroadcast-rcon-to-ops=true\nmotd=x\n";
        let saved = save_server_properties(dir.path(), edited);
        assert_eq!(saved.warning, None);
        assert_eq!(read_saved(dir.path(), "server.properties"), edited);

        apply_server_properties(ApplyServerPropertiesPayload {
            directory: dir.path().to_string_lossy().to_string(),
            updates: vec![PropertyUpdate {
                key: "broadcast-rcon-to-ops".to_string(),
                value: "true".to_string(),
            }],
        })
        .unwrap();
    }

    #[test]
    fn apply_refuses_rcon_values_mserve_would_revert_on_start() {
        let dir = tempfile::tempdir().unwrap();
        let apply = |key: &str, value: &str| {
            apply_server_properties(ApplyServerPropertiesPayload {
                directory: dir.path().to_string_lossy().to_string(),
                updates: vec![PropertyUpdate {
                    key: key.to_string(),
                    value: value.to_string(),
                }],
            })
        };

        for (key, value) in [("enable-rcon", "false"), ("broadcast-rcon-to-ops", "true")] {
            let err = apply(key, value).unwrap_err();
            assert!(err.contains("mserve manages RCON"), "{err}");
        }
        assert!(!dir.path().join("server.properties").exists());

        // The security audit's fix sets the value mserve provisions anyway.
        apply("broadcast-rcon-to-ops", "false").unwrap();
        assert_eq!(
            read_saved(dir.path(), "server.properties"),
            "broadcast-rcon-to-ops=false\n"
        );
    }

    #[test]
    fn the_editor_explains_a_non_utf8_yaml_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("bukkit.yml"), b"name: Caf\xe9\n").unwrap();
        let err =
            read_managed_server_config_file(managed_request(dir.path(), "bukkit.yml")).unwrap_err();
        assert!(err.starts_with("bukkit.yml contains characters"), "{err}");
    }
}
