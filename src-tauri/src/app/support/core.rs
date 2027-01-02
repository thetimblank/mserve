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
    replace_file_with(path, None, |temp| temp.write_all(bytes))
}

/// [`replace_file`] for contents `write` produces piece by piece, such as a jar
/// that is too big to hold in memory. An error from `write` counts like any other.
///
/// `permissions` (Unix only) are given to the file instead of the ones it has.
/// The temp file never has wider ones either, so they can protect a secret.
pub(in crate::app) fn replace_file_with<T>(
    path: &Path,
    permissions: Option<fs::Permissions>,
    write: impl FnOnce(&mut File) -> io::Result<T>,
) -> io::Result<T> {
    let target = follow_symlinks(path);
    let temp_path = target.with_file_name(format!(
        "{TEMP_FILE_PREFIX}{:08x}{TEMP_FILE_SUFFIX}",
        rand::random::<u32>()
    ));

    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if permissions.is_some() {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut temp = options.open(&temp_path)?;
    let written = fill_temp_file(&mut temp, &target, permissions, write);
    // Windows can't rename a file that is still open.
    drop(temp);
    let replaced = written.and_then(|value| rename_over(&temp_path, &target).map(|()| value));
    if replaced.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    replaced
}

/// Copies the file `source` to `target` the way [`replace_file`] writes: `target`
/// is the old file or the whole new one, never a cut-off copy. Like `fs::copy`, it
/// gets the permissions of `source` (Unix).
pub(in crate::app) fn copy_over(source: &Path, target: &Path) -> io::Result<()> {
    let mut source = File::open(source)?;
    let permissions = source.metadata()?.permissions();
    replace_file_with(target, Some(permissions), |temp| {
        io::copy(&mut source, temp).map(|_| ())
    })
}

// Not the target's name and extension, so nothing takes a temp file left by a
// crash for a jar or a config file.
const TEMP_FILE_PREFIX: &str = ".mserve-";
const TEMP_FILE_SUFFIX: &str = ".tmp";

/// Whether `name` is a temp file of [`replace_file`], which only outlives the
/// write when mserve was killed during it.
pub(in crate::app) fn is_temp_file_name(name: &OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix(TEMP_FILE_PREFIX))
        .and_then(|name| name.strip_suffix(TEMP_FILE_SUFFIX))
        .is_some_and(|id| id.len() == 8 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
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
fn fill_temp_file<T>(
    temp: &mut File,
    target: &Path,
    permissions: Option<fs::Permissions>,
    write: impl FnOnce(&mut File) -> io::Result<T>,
) -> io::Result<T> {
    // Before the contents, which can hold passwords. Best effort: only root can
    // give a file away, and some filesystems have no permissions.
    #[cfg(unix)]
    {
        let existing = fs::metadata(target).ok();
        if let Some(existing) = &existing {
            use std::os::unix::fs::{MetadataExt, fchown};
            let _ = fchown(&*temp, None, Some(existing.gid()));
            let _ = fchown(&*temp, Some(existing.uid()), None);
        }
        let permissions = permissions.or_else(|| existing.map(|existing| existing.permissions()));
        if let Some(permissions) = permissions {
            let _ = temp.set_permissions(permissions);
        }
    }
    let value = write(temp)?;
    // Without this, a power loss can keep the rename but lose the contents.
    temp.sync_all()?;
    Ok(value)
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
        copy_over(src, dest)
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

    copy_over(&source_path, &destination)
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

    #[test]
    fn a_write_that_fails_halfway_leaves_the_old_file_or_none() {
        // (BUG-126)
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.jar");
        let write_half = || {
            replace_file_with(&path, None, |temp| {
                temp.write_all(b"half")?;
                assert_eq!(
                    fs::read_dir(dir.path())
                        .unwrap()
                        .filter(|entry| is_temp_file_name(&entry.as_ref().unwrap().file_name()))
                        .count(),
                    1
                );
                Err::<(), _>(io::Error::from(io::ErrorKind::StorageFull))
            })
        };

        assert_eq!(write_half().unwrap_err().kind(), io::ErrorKind::StorageFull);
        assert!(file_names(dir.path()).is_empty());

        fs::write(&path, "old jar").unwrap();
        write_half().unwrap_err();
        assert_eq!(fs::read(&path).unwrap(), b"old jar");
        assert_eq!(file_names(dir.path()), ["server.jar"]);
    }

    #[test]
    fn only_our_own_temp_files_are_recognized() {
        assert!(is_temp_file_name(OsStr::new(".mserve-0a1b2c3d.tmp")));
        for name in [
            ".mserve-pending.json",
            ".mserve-swap.tmp",
            "0a1b2c3d.tmp",
            ".mserve-0a1b2c3d.jar",
        ] {
            assert!(!is_temp_file_name(OsStr::new(name)), "{name}");
        }
    }

    #[test]
    fn copy_over_never_writes_into_the_existing_file() {
        // (BUG-126) The second name shows what an in-place copy would do to it.
        let dir = tempfile::tempdir().unwrap();
        let (source, target) = (dir.path().join("new"), dir.path().join("target"));
        fs::write(&source, "new").unwrap();
        fs::write(&target, "old contents").unwrap();
        fs::hard_link(&target, dir.path().join("original")).unwrap();

        copy_over(&source, &target).unwrap();

        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert_eq!(
            fs::read(dir.path().join("original")).unwrap(),
            b"old contents"
        );
        assert_eq!(file_names(dir.path()), ["new", "original", "target"]);
    }

    #[test]
    fn a_jar_appears_in_the_server_folder_only_once_it_is_whole() {
        // (BUG-126) A crash during the copy leaves what is there at that moment.
        use std::io::{Read, Seek, SeekFrom};
        use std::sync::atomic::{AtomicBool, Ordering};
        const SIZE: usize = 32 * 1024 * 1024;
        let wizard = tempfile::tempdir().unwrap();
        let source = wizard.path().join("paper.jar");
        fs::write(&source, vec![b'x'; SIZE]).unwrap();
        let server = tempfile::tempdir().unwrap();
        let jar = server.path().join("paper.jar");
        let is_whole = || {
            let Ok(mut file) = File::open(&jar) else {
                return false;
            };
            let mut last = [0];
            file.seek(SeekFrom::Start(SIZE as u64 - 1)).is_ok()
                && file.read_exact(&mut last).is_ok()
                && last == *b"x"
        };

        let copied = AtomicBool::new(false);
        thread::scope(|scope| {
            let watcher = scope.spawn(|| {
                while !copied.load(Ordering::Relaxed) {
                    if jar.exists() && !is_whole() {
                        return false;
                    }
                }
                true
            });
            let result = copy_jar_to_server_directory(server.path(), source.to_str().unwrap());
            copied.store(true, Ordering::Relaxed);
            result.unwrap();
            assert!(watcher.join().unwrap(), "a cut-off jar was visible");
        });

        assert!(is_whole());
        assert_eq!(file_names(server.path()), ["paper.jar"]);
    }

    #[cfg(windows)]
    #[test]
    fn a_move_that_has_to_copy_never_writes_into_the_existing_file() {
        // (BUG-126) Another drive is the usual reason; a file that can be read but
        // not renamed takes the same path.
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let dir = tempfile::tempdir().unwrap();
        let (source, target) = (dir.path().join("new.part"), dir.path().join("plugin.jar"));
        fs::write(&source, "new").unwrap();
        fs::write(&target, "old contents").unwrap();
        fs::hard_link(&target, dir.path().join("original")).unwrap();
        let _holder = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&source)
            .unwrap();

        move_file_with_fallback(&source, &target).unwrap();

        assert_eq!(fs::read(&target).unwrap(), b"new");
        assert_eq!(
            fs::read(dir.path().join("original")).unwrap(),
            b"old contents"
        );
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
    fn given_permissions_replace_the_files_own_and_hold_while_writing() {
        // (BUG-126)
        use std::os::unix::fs::PermissionsExt;
        let mode = |metadata: fs::Metadata| metadata.permissions().mode() & 0o777;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.key");
        fs::write(&path, "before").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();

        let owner_only = fs::Permissions::from_mode(0o600);
        let while_writing = replace_file_with(&path, Some(owner_only), |temp| {
            temp.write_all(b"after")?;
            temp.metadata().map(mode)
        })
        .unwrap();
        assert_eq!(while_writing, 0o600);
        assert_eq!(mode(fs::metadata(&path).unwrap()), 0o600);

        // A copy takes them from its source, also for a file that wasn't there.
        for copy in ["existing", "missing"] {
            let copy = dir.path().join(copy);
            if copy.ends_with("existing") {
                fs::write(&copy, "before").unwrap();
                fs::set_permissions(&copy, fs::Permissions::from_mode(0o644)).unwrap();
            }
            copy_over(&path, &copy).unwrap();
            assert_eq!(mode(fs::metadata(&copy).unwrap()), 0o600);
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
