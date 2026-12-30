//! Mod loaders that ship an installer instead of a server jar (Forge, and
//! NeoForge inside modpacks). The installer has to run in the server directory,
//! so these servers are installed in place and then adopted by
//! `initialize_server`, like a modpack.

use super::super::support::{
    BoundedOutput, Checksum, download_to_file, http_client, no_window_command, output_with_timeout,
};
use super::providers::{forge_installer, resolve_vanilla};
use super::run_blocking;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);
/// Upper bound on one Forge/NeoForge installer run. It downloads the vanilla
/// jar and every library itself (each connection already times out after a
/// few seconds), so this is generous for slow connections; it only exists so a
/// hung JVM or processor step can't block the wizard forever.
const LOADER_INSTALLER_TIMEOUT: Duration = Duration::from_secs(30 * 60);

pub(in crate::app) struct LoaderInstall {
    pub(in crate::app) provider_name: String,
    pub(in crate::app) loader_version: String,
    /// Launch file relative to the server directory.
    pub(in crate::app) file: String,
}

fn loader_display_name(provider_name: &str) -> &str {
    match provider_name {
        "forge" => "Forge",
        "neoforge" => "NeoForge",
        other => other,
    }
}

/// Runs a Forge/NeoForge installer jar (`--installServer`) inside the server
/// directory, then removes the installer artifacts.
pub(in crate::app) fn run_loader_installer(
    client: &reqwest::blocking::Client,
    directory: &Path,
    java_executable: Option<&str>,
    provider_name: &str,
    installer_url: &str,
    installer_checksum: Option<&Checksum>,
    loader_version: &str,
) -> Result<LoaderInstall, String> {
    let display_name = loader_display_name(provider_name);
    let java = java_executable
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            format!(
                "Installing {display_name} requires a Java runtime. Install Java first (see the Java guide)."
            )
        })?;
    if !PathBuf::from(java).is_file() {
        return Err(format!("Java executable was not found at \"{java}\"."));
    }

    let installer_path = directory.join("mserve-loader-installer.jar");
    download_to_file(
        client,
        installer_url,
        &installer_path,
        installer_checksum,
        |_, _| {},
    )?;

    let result = run_installer_process(
        no_window_command(java)
            .arg("-jar")
            .arg(&installer_path)
            .arg("--installServer")
            .arg(directory)
            .current_dir(directory),
        display_name,
        LOADER_INSTALLER_TIMEOUT,
    );

    // Best-effort cleanup of installer artifacts regardless of outcome.
    let _ = fs::remove_file(&installer_path);
    let _ = fs::remove_file(directory.join("mserve-loader-installer.jar.log"));
    result?;

    Ok(LoaderInstall {
        provider_name: provider_name.to_string(),
        loader_version: loader_version.to_string(),
        file: resolve_post_install_launch_file(directory),
    })
}

/// Runs the installer process, killing it once `timeout` passes, and turns a
/// failure into a short message with the last few lines it printed.
fn run_installer_process(
    command: &mut Command,
    display_name: &str,
    timeout: Duration,
) -> Result<(), String> {
    let output = match output_with_timeout(command, timeout)
        .map_err(|err| format!("Failed to run the {display_name} installer: {err}"))?
    {
        BoundedOutput::Finished(output) => output,
        BoundedOutput::TimedOut => {
            return Err(format!(
                "The {display_name} installer took too long and was stopped. Try again, or pick a different {display_name} version if it keeps happening."
            ));
        }
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        // Each stream has its own share: the installer prints the cause last on
        // stdout, and warnings on stderr must not push it out.
        let mut lines = last_lines(&stdout, 5);
        lines.extend(last_lines(&stderr, 3));
        let tail = lines.join(" | ");
        return Err(format!("The {display_name} installer failed: {tail}"));
    }
    Ok(())
}

/// The last `count` lines of `text` that aren't blank.
fn last_lines(text: &str, count: usize) -> Vec<&str> {
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    lines[lines.len().saturating_sub(count)..].to_vec()
}

/// After a Forge/NeoForge install: modern versions launch through an argfile
/// (the runtime probes for it), so the recorded jar is only a placeholder.
/// Legacy Forge (pre-1.17) leaves a launchable `forge-*.jar` in the root.
fn resolve_post_install_launch_file(directory: &Path) -> String {
    let argfile_roots = [
        directory
            .join("libraries")
            .join("net")
            .join("neoforged")
            .join("neoforge"),
        directory
            .join("libraries")
            .join("net")
            .join("minecraftforge")
            .join("forge"),
    ];
    for root in argfile_roots {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.path().join("win_args.txt").is_file()
                || entry.path().join("unix_args.txt").is_file()
            {
                return "server.jar".to_string();
            }
        }
    }

    if let Ok(entries) = fs::read_dir(directory) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let lowered = name.to_lowercase();
            if lowered.starts_with("forge-") && lowered.ends_with(".jar") {
                return name;
            }
        }
    }

    "server.jar".to_string()
}

/// Runs `install` against a directory that must be missing or empty. On
/// failure everything it wrote is removed, so a retry can proceed.
pub(in crate::app) fn install_into_fresh_directory<T>(
    directory: &Path,
    install: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    if directory.as_os_str().is_empty() {
        return Err("Server directory is required.".to_string());
    }

    let existed = directory.exists();
    if existed {
        let is_empty_dir = directory.is_dir()
            && fs::read_dir(directory)
                .map(|mut entries| entries.next().is_none())
                .unwrap_or(false);
        if !is_empty_dir {
            return Err("The target directory already exists and is not empty.".to_string());
        }
    } else {
        fs::create_dir_all(directory).map_err(|err| err.to_string())?;
    }

    let result = install();
    if result.is_err() {
        // The directory was empty (or missing) before the install, so everything
        // in it is a half-finished install.
        let _ = fs::remove_dir_all(directory);
        if existed {
            let _ = fs::create_dir_all(directory);
        }
    }
    result
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct InstallLoaderServerPayload {
    /// Target server directory; must not exist yet (or be an empty directory).
    directory: String,
    /// Only "forge" for now.
    provider: String,
    minecraft_version: String,
    /// The loader build picked in the wizard (`resolve_provider_version`).
    loader_version: String,
    /// Java executable that runs the installer.
    #[serde(default)]
    java_executable: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct InstallLoaderServerResult {
    directory: String,
    provider_name: String,
    loader_version: String,
    minecraft_version: String,
    /// The launch jar relative to the directory (a placeholder for argfile
    /// launches, which the runtime resolves itself).
    file: String,
    jdk_versions: Vec<u32>,
}

#[tauri::command]
pub(in crate::app) async fn install_loader_server(
    payload: InstallLoaderServerPayload,
) -> Result<InstallLoaderServerResult, String> {
    run_blocking(move || install_loader_server_blocking(&payload)).await
}

fn install_loader_server_blocking(
    payload: &InstallLoaderServerPayload,
) -> Result<InstallLoaderServerResult, String> {
    let provider = payload.provider.trim().to_lowercase();
    if provider != "forge" {
        return Err(format!(
            "{} servers can't be installed this way.",
            payload.provider.trim()
        ));
    }
    let minecraft_version = payload.minecraft_version.trim();
    let loader_version = payload.loader_version.trim();
    let directory = PathBuf::from(payload.directory.trim());
    let client = http_client(DOWNLOAD_TIMEOUT)?;

    let installer = forge_installer(&client, minecraft_version, loader_version)?;
    let checksum = Checksum::from_hex(Checksum::Sha1, installer.sha1.as_deref());

    let loader = install_into_fresh_directory(&directory, || {
        run_loader_installer(
            &client,
            &directory,
            payload.java_executable.as_deref(),
            &provider,
            &installer.url,
            checksum.as_ref(),
            loader_version,
        )
    })?;

    // Best-effort Java requirement from Mojang's metadata for this MC version.
    let jdk_versions = resolve_vanilla(&client, minecraft_version)
        .map(|resolved| resolved.jdk_versions)
        .unwrap_or_default();

    Ok(InstallLoaderServerResult {
        directory: directory.to_string_lossy().to_string(),
        provider_name: loader.provider_name,
        loader_version: loader.loader_version,
        minecraft_version: minecraft_version.to_string(),
        file: loader.file,
        jdk_versions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// A harmless child that runs for ~30s and prints a little, on every OS.
    fn long_running_command() -> Command {
        if cfg!(windows) {
            let mut command = no_window_command("ping");
            command.args(["-n", "30", "127.0.0.1"]);
            command
        } else {
            let mut command = no_window_command("sh");
            command.args(["-c", "echo installing; sleep 30"]);
            command
        }
    }

    #[test]
    fn hung_installer_is_stopped_after_the_timeout() {
        let started = Instant::now();
        let result = run_installer_process(
            &mut long_running_command(),
            "Forge",
            Duration::from_millis(500),
        );
        let error = result.unwrap_err();
        assert!(error.contains("took too long"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(15));
    }

    #[test]
    fn hung_installer_timeout_still_cleans_up_the_fresh_directory() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("server");
        let result = install_into_fresh_directory(&directory, || {
            fs::write(directory.join("half-installed.jar"), b"x").unwrap();
            run_installer_process(
                long_running_command().current_dir(&directory),
                "NeoForge",
                Duration::from_millis(500),
            )
        });
        assert!(result.unwrap_err().contains("took too long"));
        assert!(!directory.exists());
    }

    #[test]
    fn failed_installer_reports_its_last_output_lines() {
        let mut command = if cfg!(windows) {
            let mut command = no_window_command("cmd");
            command.args(["/C", "echo library download failed & exit 3"]);
            command
        } else {
            let mut command = no_window_command("sh");
            command.args(["-c", "echo library download failed; exit 3"]);
            command
        };
        let error =
            run_installer_process(&mut command, "Forge", Duration::from_secs(60)).unwrap_err();
        assert!(error.starts_with("The Forge installer failed:"), "{error}");
        assert!(error.contains("library download failed"), "{error}");
    }

    #[test]
    fn stderr_warnings_do_not_hide_the_installers_error() {
        // (BUG-068) Only the last 5 lines of both streams together were kept.
        let script: Vec<String> = std::iter::once("echo library download failed".to_string())
            .chain((1..=6).map(|n| format!("echo warning {n} 1>&2")))
            .chain(std::iter::once("exit 3".to_string()))
            .collect();
        let mut command = if cfg!(windows) {
            let mut command = no_window_command("cmd");
            command.args(["/C", &script.join("& ")]);
            command
        } else {
            let mut command = no_window_command("sh");
            command.args(["-c", &script.join("; ")]);
            command
        };
        let error =
            run_installer_process(&mut command, "Forge", Duration::from_secs(60)).unwrap_err();
        assert!(error.contains("library download failed"), "{error}");
        assert!(error.contains("warning 6"), "{error}");
        assert!(!error.contains("warning 3"), "{error}");
    }

    #[test]
    fn fresh_directory_install_cleans_up_on_failure() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("server");
        let result: Result<(), String> = install_into_fresh_directory(&directory, || {
            fs::write(directory.join("half-installed.jar"), b"x").unwrap();
            Err("installer failed".to_string())
        });
        assert_eq!(result, Err("installer failed".to_string()));
        assert!(!directory.exists());
    }

    #[test]
    fn fresh_directory_install_refuses_a_non_empty_directory() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("server.properties"), b"").unwrap();
        let result = install_into_fresh_directory(root.path(), || Ok(()));
        assert!(result.is_err());
        // The existing files are left alone.
        assert!(root.path().join("server.properties").is_file());
    }

    #[test]
    fn legacy_forge_launches_its_root_jar() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("minecraft_server.1.12.2.jar"), b"").unwrap();
        fs::write(root.path().join("forge-1.12.2-14.23.5.2860.jar"), b"").unwrap();
        assert_eq!(
            resolve_post_install_launch_file(root.path()),
            "forge-1.12.2-14.23.5.2860.jar"
        );
    }

    #[test]
    fn modern_forge_launches_through_its_argfile() {
        let root = tempfile::tempdir().unwrap();
        let version_dir = root
            .path()
            .join("libraries")
            .join("net")
            .join("minecraftforge")
            .join("forge")
            .join("1.21.1-52.1.20");
        fs::create_dir_all(&version_dir).unwrap();
        fs::write(version_dir.join("win_args.txt"), b"").unwrap();
        assert_eq!(resolve_post_install_launch_file(root.path()), "server.jar");
    }
}
