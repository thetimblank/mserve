use super::super::RuntimeServerConfig;
use super::file_errors::is_locked_by_another_program;
use std::env;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

/// Windows process-creation flag that suppresses the console window that would
/// otherwise be allocated when a GUI (no-console) build spawns a child process.
/// <https://learn.microsoft.com/windows/win32/procthread/process-creation-flags>
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Builds a [`Command`] for `program` that will not flash a console window on
/// Windows. In release builds the app has no attached console, so every spawned
/// child (powershell, netsh, java, etc.) would otherwise pop up its own terminal
/// and stall the UI. On non-Windows platforms this is just `Command::new`.
///
/// Always use this instead of `Command::new` for any process the app spawns.
pub(in crate::app) fn no_window_command<S: AsRef<OsStr>>(program: S) -> Command {
    #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
    let mut command = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Reads a UTF-8 file, returning `Ok(None)` when it doesn't exist (so a missing
/// optional config isn't an error). Other I/O failures propagate as strings.
pub(in crate::app) fn read_optional_file(path: &Path) -> Result<Option<String>, String> {
    if !path.exists() {
        return Ok(None);
    }
    fs::read_to_string(path)
        .map(Some)
        .map_err(|err| err.to_string())
}

/// Writes `content` to `path` with [`replace_file`], creating any missing parent
/// directories first.
pub(in crate::app) fn write_file_creating_dirs(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    replace_file(path, content.as_bytes()).map_err(|err| err.to_string())
}

/// Replaces the contents of `path` in one step: the new contents go to a temp
/// file next to it, which is then renamed over it. A crash, a power loss or a
/// full disk leaves the old file or the new one, never a partial one, and any
/// error leaves the old file unchanged. The file is created if it is missing.
///
/// Behaves like an in-place write otherwise: a file the user may not write to is
/// refused, its owner and permissions are kept (Unix), and a symlink is written
/// through (its target is replaced, not the link).
pub(in crate::app) fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let target = follow_symlinks(path);
    let mut temp_name = target.file_name().unwrap_or_default().to_os_string();
    temp_name.push(format!(".{:08x}.tmp", rand::random::<u32>()));
    let temp_path = target.with_file_name(temp_name);

    let mut temp = File::options()
        .write(true)
        .create_new(true)
        .open(&temp_path)?;
    let written = fill_temp_file(&mut temp, &target, bytes);
    // Windows can't rename a file that is still open.
    drop(temp);
    let replaced = written.and_then(|()| rename_over(&temp_path, &target));
    if replaced.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    replaced
}

/// The file `path` leads to, which may not exist yet. `fs::canonicalize` can't
/// resolve a link to a missing file.
fn follow_symlinks(path: &Path) -> PathBuf {
    const MAX_LINKS: usize = 40;
    let mut target = path.to_path_buf();
    for _ in 0..MAX_LINKS {
        let Ok(link) = fs::read_link(&target) else {
            break;
        };
        // Relative links start at the link's directory; `join` keeps absolute ones.
        target = target.parent().unwrap_or(Path::new("")).join(link);
    }
    target
}

#[cfg_attr(not(unix), allow(unused_variables))]
fn fill_temp_file(temp: &mut File, target: &Path, bytes: &[u8]) -> io::Result<()> {
    // Before the contents, which can hold passwords. Best effort: only root can
    // give a file away, and some filesystems have no permissions.
    #[cfg(unix)]
    if let Ok(existing) = fs::metadata(target) {
        use std::os::unix::fs::{MetadataExt, fchown};
        let _ = fchown(&*temp, None, Some(existing.gid()));
        let _ = fchown(&*temp, Some(existing.uid()), None);
        let _ = temp.set_permissions(existing.permissions());
    }
    temp.write_all(bytes)?;
    // Without this, a power loss can keep the rename but lose the contents.
    temp.sync_all()
}

/// Renames `temp_path` over `target`, waiting briefly for a program that holds
/// either one open (antivirus, a sync client) to let go.
pub(in crate::app) fn rename_over(temp_path: &Path, target: &Path) -> io::Result<()> {
    const RETRIES: u32 = 5;
    const RETRY_DELAY: Duration = Duration::from_millis(50);
    let mut retries = 0;
    loop {
        let err = match check_replaceable(target) {
            Ok(()) => match fs::rename(temp_path, target) {
                Ok(()) => return Ok(()),
                Err(err) => err,
            },
            Err(err) if is_locked_by_another_program(&err) => err,
            Err(err) => return Err(err),
        };
        if retries == RETRIES {
            return Err(err);
        }
        retries += 1;
        thread::sleep(RETRY_DELAY);
    }
}

/// Opens `target` the way replacing it needs, without changing it. On Linux a
/// rename ignores a read-only target, and on Windows it reports a target held by
/// another program as "access denied"; opening it gives the real reason.
fn check_replaceable(target: &Path) -> io::Result<()> {
    let mut options = File::options();
    options.write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const GENERIC_WRITE: u32 = 0x4000_0000;
        const DELETE: u32 = 0x0001_0000;
        options.access_mode(GENERIC_WRITE | DELETE);
    }
    match options.open(target) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

pub(in crate::app) fn home_dir() -> PathBuf {
    if let Some(home) = env::var_os("HOME") {
        return PathBuf::from(home);
    }
    if let Some(user_profile) = env::var_os("USERPROFILE") {
        return PathBuf::from(user_profile);
    }
    PathBuf::from("")
}

pub(in crate::app) fn move_file_with_fallback(src: &Path, dest: &Path) -> Result<(), String> {
    if src == dest {
        return Ok(());
    }

    if let Err(rename_err) = fs::rename(src, dest) {
        fs::copy(src, dest)
            .map_err(|copy_err| format!("rename: {rename_err}; copy: {copy_err}"))?;
        fs::remove_file(src).ok();
    }

    Ok(())
}

pub(in crate::app) fn copy_jar_to_server_directory(
    directory: &Path,
    jar_path: &str,
) -> Result<(String, String), String> {
    let jar_path = jar_path.trim();

    if jar_path.is_empty() {
        return Err("Server jar file path is required.".to_string());
    }

    let source_path = PathBuf::from(jar_path);

    if !source_path.exists() {
        return Err(format!("Server jar file not found: {jar_path}"));
    }

    if !source_path.is_file() {
        return Err(format!("Path is not a file: {jar_path}"));
    }

    if !jar_path.to_lowercase().ends_with(".jar") {
        return Err("Server file must be a .jar file.".to_string());
    }

    let filename = source_path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "Invalid jar filename.".to_string())?
        .to_string();

    let destination = directory.join(&filename);

    if destination.exists() {
        return Ok((
            filename.clone(),
            format!("Server jar file '{filename}' already exists in the server directory."),
        ));
    }

    fs::copy(&source_path, &destination)
        .map_err(|err| format!("Failed to copy jar file to server directory: {err}"))?;

    Ok((
        filename.clone(),
        format!("Copied '{filename}' to server directory."),
    ))
}

pub(in crate::app) fn write_eula(directory: &Path) -> Result<(), String> {
    let content = [
        "#By changing the setting below to TRUE you are indicating your agreement to our EULA (https://aka.ms/MinecraftEULA).",
        "eula=true",
        "",
    ]
    .join("\n");

    replace_file(&directory.join("eula.txt"), content.as_bytes()).map_err(|err| err.to_string())
}

pub(in crate::app) fn server_key(directory: &str) -> String {
    directory.trim().replace('\\', "/").to_lowercase()
}

pub(in crate::app) fn get_runtime_config(directory: &Path) -> Result<RuntimeServerConfig, String> {
    let mserve_path = directory.join("mserve.json");
    if !mserve_path.exists() {
        return Err("mserve.json not found in server directory.".to_string());
    }

    let data = fs::read_to_string(&mserve_path).map_err(|err| err.to_string())?;
    let parsed: RuntimeServerConfig = serde_json::from_str(&data).map_err(|err| err.to_string())?;

    Ok(parsed)
}

pub(in crate::app) fn open_path_in_file_manager(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let normalized = dunce::canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf())
            .to_string_lossy()
            .replace('/', "\\");

        no_window_command("explorer")
            .arg(normalized)
            .spawn()
            .map_err(|err| err.to_string())?;
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        no_window_command("open")
            .arg(path)
            .spawn()
            .map_err(|err| err.to_string())?;
        return Ok(());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        no_window_command("xdg-open")
            .arg(path)
            .spawn()
            .map_err(|err| err.to_string())?;
        return Ok(());
    }

    #[allow(unreachable_code)]
    Err("Unsupported platform.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::support::testkit::assert_a_refused_write_keeps;

    fn file_names(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn replace_file_creates_and_replaces_without_leftovers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");

        replace_file(&path, b"a much longer first version").unwrap();
        replace_file(&path, b"short").unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"short");
        assert_eq!(file_names(dir.path()), ["config.yml"]);
    }

    #[test]
    // The test's own file: making it writable again doesn't widen access to anything.
    #[allow(clippy::permissions_set_readonly_false)]
    fn replace_file_refuses_a_read_only_file_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");
        fs::write(&path, "before").unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions.clone()).unwrap();

        let result = replace_file(&path, b"after");

        permissions.set_readonly(false);
        fs::set_permissions(&path, permissions).unwrap();
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read(&path).unwrap(), b"before");
        assert_eq!(file_names(dir.path()), ["config.yml"]);
    }

    #[test]
    fn concurrent_replaces_never_mix_or_fail() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");
        thread::scope(|scope| {
            for writer in b'a'..=b'd' {
                let path = &path;
                scope.spawn(move || {
                    for _ in 0..10 {
                        replace_file(path, &[writer; 4096]).unwrap();
                    }
                });
            }
        });

        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 4096);
        assert!(bytes.iter().all(|byte| *byte == bytes[0]));
        assert_eq!(file_names(dir.path()), ["config.yml"]);
    }

    #[test]
    fn writing_the_eula_never_writes_into_the_existing_file() {
        // (BUG-090) A second name for the file shows what an in-place write,
        // which a crash can cut off, would do to it.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("eula.txt");
        fs::write(&path, "eula=false\n").unwrap();
        fs::hard_link(&path, dir.path().join("original")).unwrap();

        write_eula(dir.path()).unwrap();

        assert!(fs::read_to_string(&path).unwrap().contains("eula=true"));
        assert_eq!(
            fs::read_to_string(dir.path().join("original")).unwrap(),
            "eula=false\n"
        );
    }

    #[test]
    fn a_refused_eula_write_keeps_the_file() {
        // (BUG-090)
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("eula.txt");
        fs::write(&path, "eula=false\n").unwrap();

        assert_a_refused_write_keeps(&path, || write_eula(dir.path()));
    }

    #[cfg(windows)]
    #[test]
    fn replace_file_waits_for_a_program_that_briefly_holds_the_file() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yml");
        fs::write(&path, "before").unwrap();
        let holder = File::options()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let release = thread::spawn(move || {
            thread::sleep(Duration::from_millis(75));
            drop(holder);
        });

        replace_file(&path, b"after").unwrap();

        release.join().unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"after");
    }

    #[cfg(unix)]
    #[test]
    fn replace_file_keeps_the_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.properties");
        for mode in [0o600, 0o664] {
            fs::write(&path, "before").unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();

            replace_file(&path, b"after").unwrap();

            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                mode
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn replace_file_writes_through_a_symlink_even_to_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let shared = dir.path().join("shared");
        fs::create_dir(&shared).unwrap();
        let link = dir.path().join("server.properties");
        std::os::unix::fs::symlink("shared/real.properties", &link).unwrap();

        for contents in ["created", "replaced"] {
            replace_file(&link, contents.as_bytes()).unwrap();

            assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
            assert_eq!(
                fs::read_to_string(shared.join("real.properties")).unwrap(),
                contents
            );
        }
        assert_eq!(file_names(&shared), ["real.properties"]);
    }
}
