use super::super::support::no_window_command;
use super::super::{JavaRuntimeDetectionResult, JavaRuntimeInfo};
use super::run_blocking;
use std::collections::HashSet;
use std::env;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::Manager;

#[derive(Clone)]
struct JavaCandidate {
    path: PathBuf,
    source: &'static str,
}

pub(in crate::app) const fn java_executable_name() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "java.exe"
    }
    #[cfg(not(target_os = "windows"))]
    {
        "java"
    }
}

fn candidate_key(path: &Path) -> String {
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
/// `dir`, the same under each nested folder. Replaces the hand-rolled traversal
/// that used to be duplicated for the common install-dir scan.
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

fn collect_managed_candidates(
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

fn collect_java_home_candidate(candidates: &mut Vec<JavaCandidate>, seen: &mut HashSet<String>) {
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
fn collect_path_candidates(candidates: &mut Vec<JavaCandidate>, seen: &mut HashSet<String>) {
    let Some(path) = env::var_os("PATH") else {
        return;
    };
    for dir in env::split_paths(&path) {
        push_candidate(candidates, seen, dir.join(java_executable_name()), "path");
    }
}

#[cfg(target_os = "windows")]
fn collect_common_install_candidates(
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
fn collect_common_install_candidates(
    candidates: &mut Vec<JavaCandidate>,
    seen: &mut HashSet<String>,
) {
    use super::super::support::home_dir;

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
fn collect_common_install_candidates(
    candidates: &mut Vec<JavaCandidate>,
    seen: &mut HashSet<String>,
) {
    use super::super::support::home_dir;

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
fn collect_common_install_candidates(
    _candidates: &mut Vec<JavaCandidate>,
    _seen: &mut HashSet<String>,
) {
}

fn extract_java_version(version_output: &str) -> Option<String> {
    for line in version_output.lines() {
        if !line.to_ascii_lowercase().contains("version") {
            continue;
        }

        if let Some(start) = line.find('"') {
            let remaining = &line[(start + 1)..];
            if let Some(end) = remaining.find('"') {
                let candidate = remaining[..end].trim();
                if !candidate.is_empty() {
                    return Some(candidate.to_string());
                }
            }
        }
    }

    for token in version_output.split_whitespace() {
        let cleaned = token.trim_matches(|ch: char| {
            !ch.is_ascii_alphanumeric() && ch != '.' && ch != '_' && ch != '-'
        });

        if cleaned.is_empty() {
            continue;
        }

        let starts_with_digit = cleaned
            .chars()
            .next()
            .is_some_and(|value| value.is_ascii_digit());

        if starts_with_digit && cleaned.contains('.') {
            return Some(cleaned.to_string());
        }
    }

    None
}

fn parse_java_major(version: &str) -> Option<u32> {
    if let Some(legacy) = version.strip_prefix("1.") {
        return legacy.split('.').next()?.parse::<u32>().ok();
    }

    let major_digits: String = version.chars().take_while(char::is_ascii_digit).collect();

    if major_digits.is_empty() {
        return None;
    }

    major_digits.parse::<u32>().ok()
}

/// Fast path: read the `release` file shipped in every modern JDK/JRE instead of
/// spawning `java -version`. The file lives at `<home>/release` where `<home>`
/// is the parent of the `bin` directory and contains `JAVA_VERSION="…"` and
/// `OS_ARCH="…"`.
fn read_release_info(java_executable: &Path) -> Option<ReleaseInfo> {
    let home = java_executable.parent()?.parent()?;
    let content = std::fs::read_to_string(home.join("release")).ok()?;
    Some(parse_release_file(&content))
}

#[derive(Default)]
struct ReleaseInfo {
    version: Option<String>,
    arch: Option<String>,
}

fn parse_release_file(content: &str) -> ReleaseInfo {
    let mut info = ReleaseInfo::default();

    for line in content.lines() {
        let Some((key, value)) = line.trim().split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"').trim();
        match key.trim() {
            "JAVA_VERSION" if info.version.is_none() && !value.is_empty() => {
                info.version = Some(value.to_string());
            }
            "OS_ARCH" if info.arch.is_none() => info.arch = normalize_java_arch(value),
            _ => {}
        }
    }

    info
}

/// Maps the JDK's `os.arch` spellings onto one name per architecture, so a
/// 32-bit `i586` JRE and a 64-bit `amd64` one can be told apart.
fn normalize_java_arch(raw: &str) -> Option<String> {
    let value = raw.trim().to_ascii_lowercase();
    let normalized = match value.as_str() {
        "" => return None,
        "amd64" | "x86_64" | "x64" => "x64",
        "x86" | "i386" | "i486" | "i586" | "i686" => "x86",
        "aarch64" | "arm64" => "aarch64",
        "arm" | "aarch32" => "arm",
        other if other.starts_with("armv") => "arm",
        other => other,
    };
    Some(normalized.to_string())
}

/// 0 = known 64-bit (or another non-32-bit arch), 1 = unknown, 2 = 32-bit. A
/// 32-bit JVM can't reserve a multi-GB heap, so it ranks last within a major.
fn arch_rank(arch: Option<&str>) -> u8 {
    match arch {
        Some("x86" | "arm") => 2,
        Some(_) => 0,
        None => 1,
    }
}

/// Newest major first; within a major, 64-bit before unknown before 32-bit,
/// then by path for a stable order.
fn compare_java_runtimes(left: &JavaRuntimeInfo, right: &JavaRuntimeInfo) -> std::cmp::Ordering {
    right
        .major_version
        .cmp(&left.major_version)
        .then_with(|| arch_rank(left.arch.as_deref()).cmp(&arch_rank(right.arch.as_deref())))
        .then_with(|| left.executable_path.cmp(&right.executable_path))
}

fn version_via_command(candidate: &JavaCandidate) -> Result<String, String> {
    let output = no_window_command(&candidate.path)
        .arg("-version")
        .output()
        .map_err(|err| {
            format!(
                "{} ({}) could not be executed: {err}",
                candidate.path.to_string_lossy(),
                candidate.source
            )
        })?;

    let combined_output = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );

    if combined_output.trim().is_empty() {
        return Err(format!(
            "{} ({}) did not return version details.",
            candidate.path.to_string_lossy(),
            candidate.source
        ));
    }

    extract_java_version(&combined_output).ok_or_else(|| {
        format!(
            "{} ({}) returned version output that could not be parsed.",
            candidate.path.to_string_lossy(),
            candidate.source
        )
    })
}

fn inspect_java_candidate(candidate: &JavaCandidate) -> Result<JavaRuntimeInfo, String> {
    let release = read_release_info(&candidate.path).unwrap_or_default();
    let version = match release.version {
        Some(value) if parse_java_major(&value).is_some() => value,
        _ => version_via_command(candidate)?,
    };

    let major_version = parse_java_major(&version).ok_or_else(|| {
        format!(
            "{} ({}) has an unsupported version format: {version}",
            candidate.path.to_string_lossy(),
            candidate.source
        )
    })?;

    Ok(JavaRuntimeInfo {
        executable_path: candidate.path.to_string_lossy().to_string(),
        major_version,
        version,
        source: candidate.source.to_string(),
        arch: release.arch,
    })
}

/// Inspects every candidate. Used by both detection and the download command so
/// a freshly extracted runtime is described the same way as a detected one.
pub(in crate::app) fn inspect_java_executable(
    path: &Path,
    source: &'static str,
) -> Result<JavaRuntimeInfo, String> {
    inspect_java_candidate(&JavaCandidate {
        path: path.to_path_buf(),
        source,
    })
}

#[tauri::command]
pub(in crate::app) async fn detect_java_runtimes(
    app: tauri::AppHandle,
) -> Result<JavaRuntimeDetectionResult, String> {
    run_blocking(move || Ok(detect_java_runtimes_blocking(&app))).await
}

fn detect_java_runtimes_blocking(app: &tauri::AppHandle) -> JavaRuntimeDetectionResult {
    let mut candidates = Vec::new();
    let mut seen_candidates = HashSet::new();

    collect_managed_candidates(app, &mut candidates, &mut seen_candidates);
    collect_java_home_candidate(&mut candidates, &mut seen_candidates);
    collect_path_candidates(&mut candidates, &mut seen_candidates);
    collect_common_install_candidates(&mut candidates, &mut seen_candidates);

    let scanned_candidates = candidates.len();

    // Inspect candidates concurrently — each one may spawn `java -version`, which
    // is slow when several runtimes are installed.
    let runtimes = Mutex::new(Vec::new());
    let errors = Mutex::new(Vec::new());

    std::thread::scope(|scope| {
        for candidate in &candidates {
            scope.spawn(|| match inspect_java_candidate(candidate) {
                Ok(runtime) => runtimes.lock().unwrap().push(runtime),
                Err(err) => errors.lock().unwrap().push(err),
            });
        }
    });

    let mut runtimes = runtimes.into_inner().unwrap();
    let errors = errors.into_inner().unwrap();

    runtimes.sort_by(compare_java_runtimes);

    JavaRuntimeDetectionResult {
        runtimes,
        errors,
        scanned_candidates,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runtime(path: &str, major_version: u32, arch: Option<&str>) -> JavaRuntimeInfo {
        JavaRuntimeInfo {
            executable_path: path.to_string(),
            major_version,
            version: format!("{major_version}.0.1"),
            source: "common_install_dir".to_string(),
            arch: arch.map(str::to_string),
        }
    }

    #[test]
    fn release_file_yields_version_and_normalized_arch() {
        let x86 = parse_release_file(
            "JAVA_VERSION=\"1.8.0_401\"\nOS_NAME=\"Windows\"\nOS_ARCH=\"i586\"\n",
        );
        assert_eq!(x86.version.as_deref(), Some("1.8.0_401"));
        assert_eq!(x86.arch.as_deref(), Some("x86"));

        let x64 = parse_release_file("JAVA_VERSION=\"21.0.5\"\nOS_ARCH=\"amd64\"\n");
        assert_eq!(x64.arch.as_deref(), Some("x64"));

        let linux_arm = parse_release_file("OS_ARCH=\"aarch64\"\nJAVA_VERSION=\"17.0.9\"\n");
        assert_eq!(linux_arm.version.as_deref(), Some("17.0.9"));
        assert_eq!(linux_arm.arch.as_deref(), Some("aarch64"));

        let no_arch = parse_release_file("JAVA_VERSION=\"17.0.9\"\n");
        assert_eq!(no_arch.arch, None);
    }

    #[test]
    fn normalize_java_arch_maps_jdk_spellings() {
        for raw in ["amd64", "x86_64", "X64"] {
            assert_eq!(normalize_java_arch(raw).as_deref(), Some("x64"), "{raw}");
        }
        for raw in ["i386", "i586", "i686", "x86"] {
            assert_eq!(normalize_java_arch(raw).as_deref(), Some("x86"), "{raw}");
        }
        for raw in ["aarch64", "arm64"] {
            assert_eq!(
                normalize_java_arch(raw).as_deref(),
                Some("aarch64"),
                "{raw}"
            );
        }
        assert_eq!(normalize_java_arch("arm").as_deref(), Some("arm"));
        assert_eq!(normalize_java_arch("ppc64le").as_deref(), Some("ppc64le"));
        assert_eq!(normalize_java_arch("  "), None);
    }

    #[test]
    fn sort_puts_64_bit_before_32_bit_within_a_major() {
        // "Program Files (x86)" sorts before "Program Files\" byte-wise, so a
        // plain path sort would pick the 32-bit JRE first.
        let mut runtimes = [
            runtime(
                r"C:\Program Files (x86)\Java\jre1.8.0_401\bin\java.exe",
                8,
                Some("x86"),
            ),
            runtime(
                r"C:\Program Files\Java\jre1.8.0_401\bin\java.exe",
                8,
                Some("x64"),
            ),
            runtime(
                r"C:\Program Files\Java\jdk-21\bin\java.exe",
                21,
                Some("x64"),
            ),
            runtime("/usr/lib/jvm/java-8/bin/java", 8, None),
        ];
        runtimes.sort_by(compare_java_runtimes);

        let order: Vec<_> = runtimes
            .iter()
            .map(|r| r.executable_path.as_str())
            .collect();
        assert_eq!(
            order,
            [
                r"C:\Program Files\Java\jdk-21\bin\java.exe",
                r"C:\Program Files\Java\jre1.8.0_401\bin\java.exe",
                "/usr/lib/jvm/java-8/bin/java",
                r"C:\Program Files (x86)\Java\jre1.8.0_401\bin\java.exe",
            ]
        );
    }
}
