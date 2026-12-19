//! Finds where Java may be installed: managed runtimes, JAVA_HOME, PATH and the usual folders per OS.

use super::java_executable_name;
use std::collections::HashSet;
use std::env;
use std::path::{Path, PathBuf};
use tauri::Manager;

#[derive(Clone)]
pub(super) struct JavaCandidate {
    pub(super) path: PathBuf,
    pub(super) source: &'static str,
}

pub(super) fn candidate_key(path: &Path) -> String {
    let value = path.to_string_lossy().to_string();

    #[cfg(target_os = "windows")]
    {
        value.to_lowercase()
    }

    #[cfg(not(target_os = "windows"))]
    {
        value
    }
}

fn normalize_candidate_path(path: PathBuf) -> PathBuf {
    dunce::canonicalize(&path).unwrap_or(path)
}

fn push_candidate(
    candidates: &mut Vec<JavaCandidate>,
    seen: &mut HashSet<String>,
    path: PathBuf,
    source: &'static str,
) {
    if !path.exists() || !path.is_file() {
        return;
    }

    let normalized = normalize_candidate_path(path);
    let key = candidate_key(&normalized);

    if seen.insert(key) {
        candidates.push(JavaCandidate {
            path: normalized,
            source,
        });
    }
}

/// Looks for `<dir>/bin/java(.exe)` and, up to `depth` directory levels below
/// `dir`, the same under each nested folder.
fn push_java_under(
    dir: &Path,
    depth: u32,
    candidates: &mut Vec<JavaCandidate>,
    seen: &mut HashSet<String>,
    source: &'static str,
) {
    if !dir.is_dir() {
        return;
    }

    push_candidate(
        candidates,
        seen,
        dir.join("bin").join(java_executable_name()),
        source,
    );

    if depth == 0 {
        return;
    }

    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            push_java_under(&path, depth - 1, candidates, seen, source);
        }
    }
}

/// Root directory where mserve stores Java runtimes it downloaded itself.
/// Shared with the download command so detection always surfaces them.
pub(in crate::app) fn managed_java_root(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path()
        .app_local_data_dir()
        .ok()
        .map(|dir| dir.join("java"))
}

pub(super) fn collect_managed_candidates(
    app: &tauri::AppHandle,
    candidates: &mut Vec<JavaCandidate>,
    seen: &mut HashSet<String>,
) {
    let Some(root) = managed_java_root(app) else {
        return;
    };

    if !root.is_dir() {
        return;
    }

    // temurin-<major>/<extracted-root>/bin/java(.exe) — scan two levels deep so
    // the vendor's nested archive folder is picked up regardless of its name.
    let Ok(entries) = std::fs::read_dir(&root) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        // Skip the download's in-flight staging (`.temurin-N.staging`) and
        // retired (`temurin-N.old`) copies; neither is a usable install.
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name.ends_with(".old") {
            continue;
        }
        if path.is_dir() {
            push_java_under(&path, 2, candidates, seen, "managed");
        }
    }
}

pub(super) fn collect_java_home_candidate(
    candidates: &mut Vec<JavaCandidate>,
    seen: &mut HashSet<String>,
) {
    let Ok(java_home) = env::var("JAVA_HOME") else {
        return;
    };

    let trimmed = java_home.trim();
    if trimmed.is_empty() {
        return;
    }

    push_candidate(
        candidates,
        seen,
        PathBuf::from(trimmed)
            .join("bin")
            .join(java_executable_name()),
        "java_home",
    );
}

/// Every `java` executable on `PATH`, in PATH order. Walks the variable
/// directly rather than spawning `where`/`which` (`which` isn't installed on
/// some minimal Linux distros).
pub(super) fn collect_path_candidates(
    candidates: &mut Vec<JavaCandidate>,
    seen: &mut HashSet<String>,
) {
    let Some(path) = env::var_os("PATH") else {
        return;
    };
    for dir in env::split_paths(&path) {
        push_candidate(candidates, seen, dir.join(java_executable_name()), "path");
    }
}

#[cfg(target_os = "windows")]
pub(super) fn collect_common_install_candidates(
    candidates: &mut Vec<JavaCandidate>,
    seen: &mut HashSet<String>,
) {
    const VENDOR_ROOTS: [&str; 11] = [
        "Java",
        "Eclipse Adoptium",
        "Adoptium",
        "AdoptOpenJDK",
        "Amazon Corretto",
        "Zulu",
        "BellSoft",
        "Microsoft",
        "Semeru",
        "RedHat",
        "GraalVM",
    ];

    let mut base_dirs: Vec<PathBuf> = Vec::new();
    for key in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
        let Ok(value) = env::var(key) else {
            continue;
        };

        let trimmed = value.trim();
        if trimmed.is_empty() {
            continue;
        }

        base_dirs.push(PathBuf::from(trimmed));
    }

    base_dirs.push(PathBuf::from(r"C:\Program Files"));
    base_dirs.push(PathBuf::from(r"C:\Program Files (x86)"));

    let mut base_seen = HashSet::new();

    for base_dir in base_dirs {
        if !base_seen.insert(candidate_key(&base_dir)) {
            continue;
        }

        for vendor in VENDOR_ROOTS {
            // <ProgramFiles>/<vendor>/bin/java.exe and one level of nested JDK
            // folders below it (e.g. .../Eclipse Adoptium/jdk-21.../bin/java.exe).
            push_java_under(
                &base_dir.join(vendor),
                1,
                candidates,
                seen,
                "common_install_dir",
            );
        }
    }
}

/// Standard Linux JVM locations: distro packages install under `/usr/lib/jvm`
/// (`/usr/lib64/jvm` on openSUSE), Oracle RPMs under `/usr/java`, and the two
/// popular per-user managers put JDKs in `~/.sdkman/candidates/java` and
/// `~/.jdks` (JetBrains).
#[cfg(target_os = "linux")]
pub(super) fn collect_common_install_candidates(
    candidates: &mut Vec<JavaCandidate>,
    seen: &mut HashSet<String>,
) {
    use crate::app::support::home_dir;

    let system_roots = [
        PathBuf::from("/usr/lib/jvm"),
        PathBuf::from("/usr/lib64/jvm"),
        PathBuf::from("/usr/lib32/jvm"),
        PathBuf::from("/usr/java"),
        PathBuf::from("/opt/java"),
        PathBuf::from("/opt/jdk"),
    ];
    let home = home_dir();
    let user_roots = [
        home.join(".sdkman").join("candidates").join("java"),
        home.join(".jdks"),
    ];

    for root in system_roots.iter().chain(user_roots.iter()) {
        push_java_under(root, 1, candidates, seen, "common_install_dir");
    }
}

/// macOS JVM bundles live under `/Library/Java/JavaVirtualMachines` (and the
/// per-user equivalent) with the actual JDK home at `Contents/Home`.
#[cfg(target_os = "macos")]
pub(super) fn collect_common_install_candidates(
    candidates: &mut Vec<JavaCandidate>,
    seen: &mut HashSet<String>,
) {
    use crate::app::support::home_dir;

    let roots = [
        PathBuf::from("/Library/Java/JavaVirtualMachines"),
        home_dir().join("Library/Java/JavaVirtualMachines"),
    ];

    for root in roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            push_java_under(
                &entry.path().join("Contents").join("Home"),
                0,
                candidates,
                seen,
                "common_install_dir",
            );
        }
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
pub(super) fn collect_common_install_candidates(
    _candidates: &mut Vec<JavaCandidate>,
    _seen: &mut HashSet<String>,
) {
}
