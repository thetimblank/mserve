#[cfg(unix)]
use super::super::support::extract_tar_gz_to_directory;
#[cfg(windows)]
use super::super::support::extract_zip_to_directory;
use super::super::support::{Checksum, download_to_file, http_client, scratch_dir};
use super::super::{
    JavaRuntimeInfo, inspect_java_executable, java_executable_name, managed_java_root,
};
use super::providers::fetch_text;
use super::run_blocking;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use tauri::Emitter;

/// Java majors with a download in flight; a second request for the same major
/// would race on the archive and the staging directory.
static DOWNLOADING: Mutex<BTreeSet<u32>> = Mutex::new(BTreeSet::new());

struct DownloadClaim(u32);

impl DownloadClaim {
    fn take(major_version: u32) -> Result<Self, String> {
        let mut downloading = DOWNLOADING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !downloading.insert(major_version) {
            return Err(format!("Java {major_version} is already being downloaded."));
        }
        Ok(Self(major_version))
    }
}

impl Drop for DownloadClaim {
    fn drop(&mut self) {
        DOWNLOADING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.0);
    }
}

const JAVA_DOWNLOAD_PROGRESS_EVENT: &str = "java-download-progress";

#[derive(Debug, serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct JavaDownloadProgressEvent {
    major_version: u32,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    progress: f64,
    done: bool,
}

/// Adoptium OS identifier. Windows ships zip archives; Linux/macOS ship
/// `.tar.gz` — both are unpacked below.
fn adoptium_os() -> Option<&'static str> {
    match std::env::consts::OS {
        "windows" => Some("windows"),
        "linux" => Some("linux"),
        "macos" => Some("mac"),
        _ => None,
    }
}

const fn adoptium_archive_extension() -> &'static str {
    if cfg!(windows) { "zip" } else { "tar.gz" }
}

fn extract_java_archive(archive_path: &Path, destination: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        extract_zip_to_directory(archive_path, destination)
    }
    #[cfg(unix)]
    {
        extract_tar_gz_to_directory(archive_path, destination)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (archive_path, destination);
        Err("Java archive extraction is not supported on this platform.".to_string())
    }
}

fn adoptium_arch() -> Option<&'static str> {
    match std::env::consts::ARCH {
        "x86_64" => Some("x64"),
        "aarch64" => Some("aarch64"),
        _ => None,
    }
}

fn find_java_executable(root: &Path, depth: u32) -> Option<PathBuf> {
    let direct = root.join("bin").join(java_executable_name());
    if direct.is_file() {
        return Some(direct);
    }

    if depth == 0 {
        return None;
    }

    let entries = fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir()
            && let Some(found) = find_java_executable(&path, depth - 1)
        {
            return Some(found);
        }
    }

    None
}

/// One entry of Adoptium's `/v3/assets/latest` response (only what we use).
#[derive(serde::Deserialize)]
struct AdoptiumAsset {
    binary: AdoptiumBinary,
}

#[derive(serde::Deserialize)]
struct AdoptiumBinary {
    package: AdoptiumPackage,
}

#[derive(serde::Deserialize)]
struct AdoptiumPackage {
    link: String,
    checksum: String,
}

/// Resolves the latest GA Temurin JRE package (download link + sha256).
fn resolve_adoptium_package(
    client: &reqwest::blocking::Client,
    major_version: u32,
    os: &str,
    arch: &str,
) -> Result<AdoptiumPackage, String> {
    let url = format!(
        "https://api.adoptium.net/v3/assets/latest/{major_version}/hotspot?architecture={arch}&image_type=jre&os={os}&vendor=eclipse"
    );
    let text = fetch_text(client, &url)?;
    let assets: Vec<AdoptiumAsset> = serde_json::from_str(&text).map_err(|err| err.to_string())?;
    assets
        .into_iter()
        .map(|asset| asset.binary.package)
        .find(|package| package.link.ends_with(adoptium_archive_extension()))
        .ok_or_else(|| format!("Adoptium has no Java {major_version} runtime for this system."))
}

/// Downloads the latest GA Eclipse Temurin JRE for `major_version` from the
/// Adoptium API, verifies its sha256, extracts it into the app-managed Java
/// directory, and returns the resolved runtime so it can be used immediately.
/// Streams progress via the `java-download-progress` event (same shape as the
/// jar download flow).
#[tauri::command]
pub(in crate::app) async fn download_java_runtime(
    app: tauri::AppHandle,
    major_version: u32,
) -> Result<JavaRuntimeInfo, String> {
    run_blocking(move || download_java_runtime_blocking(&app, major_version)).await
}

fn download_java_runtime_blocking(
    app: &tauri::AppHandle,
    major_version: u32,
) -> Result<JavaRuntimeInfo, String> {
    let os = adoptium_os().ok_or_else(|| {
        "Automatic Java download isn't supported on this platform yet. Use the Java guide to install Java manually.".to_string()
    })?;
    let arch = adoptium_arch().ok_or_else(|| {
        "Automatic Java download isn't supported on this CPU architecture yet. Use the Java guide to install Java manually.".to_string()
    })?;

    let _claim = DownloadClaim::take(major_version)?;

    let managed_root = managed_java_root(app).ok_or_else(|| {
        "Could not resolve the app data directory for Java downloads.".to_string()
    })?;
    let install_dir = managed_root.join(format!("temurin-{major_version}"));

    let client = http_client(Duration::from_secs(600))?;
    let package = resolve_adoptium_package(&client, major_version, os, arch)?;

    let archive_path = scratch_dir("java-downloads")?.join(format!(
        "temurin-{major_version}.{}",
        adoptium_archive_extension()
    ));

    let emit_progress = |downloaded: u64, total_bytes: Option<u64>, done: bool| {
        let progress = match total_bytes {
            Some(0) | None => {
                if done {
                    1.0
                } else {
                    0.0
                }
            }
            Some(total) => (downloaded as f64 / total as f64).clamp(0.0, 1.0),
        };

        let _ = app.emit(
            JAVA_DOWNLOAD_PROGRESS_EVENT,
            JavaDownloadProgressEvent {
                major_version,
                downloaded_bytes: downloaded,
                total_bytes,
                progress,
                done,
            },
        );
    };

    emit_progress(0, None, false);

    let mut total_bytes = None;
    let checksum = Checksum::Sha256(package.checksum);
    let downloaded_bytes = download_to_file(
        &client,
        &package.link,
        &archive_path,
        Some(&checksum),
        |downloaded, total| {
            total_bytes = total;
            emit_progress(downloaded, total, false);
        },
    )
    .map_err(|err| format!("Java {major_version} download failed: {err}"))?;

    // Extract next to the install, then swap it in, so a failure (or a runtime
    // that's in use and locked) never leaves a half-deleted install behind.
    let staging_dir = managed_root.join(format!(".temurin-{major_version}.staging"));
    let _ = fs::remove_dir_all(&staging_dir);
    let extracted = fs::create_dir_all(&staging_dir)
        .map_err(|err| err.to_string())
        .and_then(|()| extract_java_archive(&archive_path, &staging_dir));
    let _ = fs::remove_file(&archive_path);
    if let Err(err) = extracted {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(err);
    }

    if let Err(err) = replace_install_dir(&staging_dir, &install_dir) {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(err);
    }

    let executable = find_java_executable(&install_dir, 3).ok_or_else(|| {
        "Java was downloaded but the java executable could not be located in the archive."
            .to_string()
    })?;

    emit_progress(downloaded_bytes, total_bytes, true);

    inspect_java_executable(&executable, "managed")
}

/// Moves a freshly extracted runtime into `install_dir`. An existing install is
/// renamed aside first (and restored if the swap fails); renaming fails cleanly
/// when a running server still has files in it open on Windows.
fn replace_install_dir(staging_dir: &Path, install_dir: &Path) -> Result<(), String> {
    if !install_dir.exists() {
        return fs::rename(staging_dir, install_dir).map_err(|err| err.to_string());
    }

    keep_runtime_folder_name(staging_dir, install_dir)?;

    let retired = install_dir.with_extension("old");
    let _ = fs::remove_dir_all(&retired);
    fs::rename(install_dir, &retired).map_err(|err| {
        format!("The existing Java install is in use (stop servers using it first): {err}")
    })?;
    if let Err(err) = fs::rename(staging_dir, install_dir) {
        let _ = fs::rename(&retired, install_dir);
        return Err(err.to_string());
    }
    let _ = fs::remove_dir_all(&retired);
    Ok(())
}

/// The one subdirectory of `dir` that holds a Java runtime (an archive's root
/// folder, such as `jdk-21.0.5+11-jre`). Stray files like `desktop.ini` or
/// `.DS_Store` are ignored; `None` when there is no such folder or several.
fn runtime_folder(dir: &Path) -> Option<PathBuf> {
    let mut runtimes = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir() && find_java_executable(path, 2).is_some());
    let only = runtimes.next()?;
    runtimes.next().is_none().then_some(only)
}

/// Adoptium names the archive's root folder after the patch release
/// (`jdk-21.0.5+11-jre` → `jdk-21.0.8+9-jre`), and servers pin the absolute
/// path to `java` inside it. Gives the staged runtime the installed one's
/// folder name so those pins keep working after the swap. The folder name can
/// then lag behind the patch version inside; detection reads the real version.
fn keep_runtime_folder_name(staging_dir: &Path, install_dir: &Path) -> Result<(), String> {
    let (Some(staged), Some(installed)) =
        (runtime_folder(staging_dir), runtime_folder(install_dir))
    else {
        return Ok(());
    };
    let Some(name) = installed.file_name() else {
        return Ok(());
    };
    if staged.file_name() == Some(name) {
        return Ok(());
    }
    fs::rename(&staged, staging_dir.join(name))
        .map_err(|err| format!("Could not prepare the downloaded Java runtime: {err}"))
}

/// The `java` that replaces a pin into one of mserve's own downloads when a
/// later download renamed the folder it names (BUG-045): the one runtime now in
/// the same `temurin-<major>` folder. `None` for any path to keep as it is.
fn find_renamed_managed_java(managed_root: &Path, java: &Path) -> Option<PathBuf> {
    if java.is_file() {
        return None;
    }
    // Detected pins are canonical, which the app data path need not be.
    let relative = java.strip_prefix(managed_root).ok().or_else(|| {
        java.strip_prefix(dunce::canonicalize(managed_root).ok()?)
            .ok()
    })?;
    let mut parts = relative.components();
    let Component::Normal(install) = parts.next()? else {
        return None;
    };
    install
        .to_str()?
        .strip_prefix("temurin-")?
        .parse::<u32>()
        .ok()?;
    if !parts.all(|part| matches!(part, Component::Normal(_))) {
        return None;
    }
    find_java_executable(&runtime_folder(&managed_root.join(install))?, 2)
}

/// `java_executable`, or the runtime that took its place (see
/// [`find_renamed_managed_java`]).
pub(in crate::app) fn follow_renamed_java(
    app: &tauri::AppHandle,
    java_executable: String,
) -> String {
    managed_java_root(app)
        .and_then(|root| find_renamed_managed_java(&root, Path::new(&java_executable)))
        .map_or(java_executable, |found| found.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_runtime(root: &Path, folder: &str, marker: &str) -> PathBuf {
        let bin = root.join(folder).join("bin");
        fs::create_dir_all(&bin).unwrap();
        let java = bin.join(java_executable_name());
        fs::write(&java, marker).unwrap();
        java
    }

    #[test]
    fn a_second_download_of_the_same_major_is_refused_until_the_first_ends() {
        // BUG-145. Majors no other test uses: the claims are process-wide.
        let first = DownloadClaim::take(901).ok().unwrap();
        assert_eq!(
            DownloadClaim::take(901).err().as_deref(),
            Some("Java 901 is already being downloaded.")
        );
        assert!(DownloadClaim::take(902).is_ok());
        drop(first);
        assert!(DownloadClaim::take(901).is_ok());
    }

    #[test]
    fn redownload_keeps_pinned_java_path_working() {
        let root = tempfile::tempdir().unwrap();
        let install_dir = root.path().join("temurin-21");
        let staging_dir = root.path().join(".temurin-21.staging");
        let pinned = write_runtime(&install_dir, "jdk-21.0.5+11-jre", "old");
        write_runtime(&staging_dir, "jdk-21.0.8+9-jre", "new");

        replace_install_dir(&staging_dir, &install_dir).unwrap();

        assert_eq!(fs::read_to_string(&pinned).unwrap(), "new");
        assert!(!staging_dir.exists());
        assert!(!install_dir.with_extension("old").exists());
        assert_eq!(fs::read_dir(&install_dir).unwrap().count(), 1);
    }

    #[test]
    fn redownload_keeps_pinned_path_despite_stray_files() {
        let root = tempfile::tempdir().unwrap();
        let install_dir = root.path().join("temurin-21");
        let staging_dir = root.path().join(".temurin-21.staging");
        let pinned = write_runtime(&install_dir, "jdk-21.0.5+11-jre", "old");
        fs::write(install_dir.join("desktop.ini"), "").unwrap();
        write_runtime(&staging_dir, "jdk-21.0.8+9-jre", "new");

        replace_install_dir(&staging_dir, &install_dir).unwrap();

        assert_eq!(fs::read_to_string(&pinned).unwrap(), "new");
        assert!(!install_dir.join("jdk-21.0.8+9-jre").exists());
    }

    #[test]
    fn a_pin_into_a_renamed_runtime_folder_finds_the_runtime() {
        // BUG-045
        let root = tempfile::tempdir().unwrap();
        let java = write_runtime(&root.path().join("temurin-21"), "jdk-21.0.8+9-jre", "new");
        let pin = |major: &str| {
            root.path()
                .join(major)
                .join("jdk-21.0.5+11-jre")
                .join("bin")
                .join(java_executable_name())
        };

        assert_eq!(
            find_renamed_managed_java(root.path(), &pin("temurin-21")),
            Some(java.clone())
        );
        // A pin that works is left alone, and so is one for another major.
        assert_eq!(find_renamed_managed_java(root.path(), &java), None);
        assert_eq!(
            find_renamed_managed_java(root.path(), &pin("temurin-17")),
            None
        );
        // Two runtimes: no telling which one the pin meant.
        write_runtime(&root.path().join("temurin-21"), "jdk-21.0.9+10-jre", "x");
        assert_eq!(
            find_renamed_managed_java(root.path(), &pin("temurin-21")),
            None
        );
    }

    #[test]
    fn a_missing_pin_outside_mserves_downloads_is_kept() {
        // BUG-045: it stays the hard error it was.
        let root = tempfile::tempdir().unwrap();
        let managed = root.path().join("java");
        write_runtime(&managed.join("temurin-21"), "jdk-21.0.8+9-jre", "new");
        for elsewhere in [
            root.path().join("temurin-21"),
            managed.join("other"),
            managed.join("temurin-21.old"),
            managed.join("temurin-21").join("..").join("temurin-21"),
        ] {
            let pin = elsewhere
                .join("jdk-21.0.5+11-jre")
                .join("bin")
                .join(java_executable_name());
            assert_eq!(find_renamed_managed_java(&managed, &pin), None, "{pin:?}");
        }
    }

    #[test]
    fn first_download_keeps_the_vendor_folder_name() {
        let root = tempfile::tempdir().unwrap();
        let install_dir = root.path().join("temurin-21");
        let staging_dir = root.path().join(".temurin-21.staging");
        write_runtime(&staging_dir, "jdk-21.0.8+9-jre", "new");

        replace_install_dir(&staging_dir, &install_dir).unwrap();

        let java = install_dir
            .join("jdk-21.0.8+9-jre")
            .join("bin")
            .join(java_executable_name());
        assert_eq!(fs::read_to_string(java).unwrap(), "new");
        assert!(!staging_dir.exists());
    }
}
