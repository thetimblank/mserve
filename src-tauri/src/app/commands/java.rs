mod candidates;

use super::super::support::no_window_command;
use super::super::{JavaRuntimeDetectionResult, JavaRuntimeInfo};
use super::run_blocking;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub(in crate::app) use candidates::*;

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
/// is the parent of the `bin` directory and contains `JAVA_VERSION="…"`,
/// `OS_ARCH="…"` and `IMPLEMENTOR="…"`.
fn read_release_info(home: &Path) -> Option<ReleaseInfo> {
    let content = std::fs::read_to_string(home.join("release")).ok()?;
    Some(parse_release_file(&content))
}

#[derive(Default)]
struct ReleaseInfo {
    version: Option<String>,
    arch: Option<String>,
    vendor: Option<String>,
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
            "IMPLEMENTOR" if info.vendor.is_none() && !value.is_empty() => {
                info.vendor = Some(value.to_string());
            }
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

/// The real Java home behind a launcher shim (Windows' `Common Files\Oracle\Java\javapath`
/// holds stubs, not an install, so there is no `release` file next to them). Asks
/// the JVM itself via `-XshowSettings:property`, which prints `java.home`.
fn java_home_via_command(java_executable: &Path) -> Option<PathBuf> {
    let output = no_window_command(java_executable)
        .args(["-XshowSettings:property", "-version"])
        .output()
        .ok()?;
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    parse_java_home_property(&combined)
}

fn parse_java_home_property(output: &str) -> Option<PathBuf> {
    output.lines().find_map(|line| {
        let (key, value) = line.trim().split_once('=')?;
        let value = value.trim();
        (key.trim() == "java.home" && !value.is_empty()).then(|| PathBuf::from(value))
    })
}

/// Inspects a candidate and also returns the Java home it belongs to, which
/// identifies the same runtime reached through different paths.
fn inspect_candidate_with_home(
    candidate: &JavaCandidate,
) -> Result<(JavaRuntimeInfo, PathBuf), String> {
    let own_home = candidate
        .path
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf);
    let mut home = own_home.clone();
    let mut release = own_home.as_deref().and_then(read_release_info);

    if release.is_none() {
        // No `release` file: either an old JRE or a launcher shim. Resolve the
        // real home so shims collapse onto the install they point at.
        if let Some(real_home) = java_home_via_command(&candidate.path) {
            release = read_release_info(&real_home);
            home = Some(real_home);
        }
    }

    let release = release.unwrap_or_default();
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

    let home = home.unwrap_or_else(|| candidate.path.clone());
    let home = dunce::canonicalize(&home).unwrap_or(home);

    Ok((
        JavaRuntimeInfo {
            executable_path: candidate.path.to_string_lossy().to_string(),
            major_version,
            version,
            source: candidate.source.to_string(),
            arch: release.arch,
            vendor: release.vendor,
        },
        home,
    ))
}

fn inspect_java_candidate(candidate: &JavaCandidate) -> Result<JavaRuntimeInfo, String> {
    inspect_candidate_with_home(candidate).map(|(runtime, _)| runtime)
}

/// Collapses entries that are the same runtime (same Java home, however they
/// were reached) into one. Keeps the entry whose executable lives inside the
/// home (the real install, not a shim); otherwise the smallest path, so the
/// result doesn't depend on thread timing.
fn dedupe_runtimes(entries: Vec<(JavaRuntimeInfo, PathBuf)>) -> Vec<JavaRuntimeInfo> {
    let mut order: Vec<String> = Vec::new();
    let mut best: HashMap<String, (JavaRuntimeInfo, bool)> = HashMap::new();

    for (runtime, home) in entries {
        let home_key = candidate_key(&home);
        let exe_key = candidate_key(Path::new(&runtime.executable_path));
        let inside_home = exe_key
            .strip_prefix(&home_key)
            .is_some_and(|rest| rest.starts_with(['/', '\\']));

        match best.get_mut(&home_key) {
            None => {
                order.push(home_key.clone());
                best.insert(home_key, (runtime, inside_home));
            }
            Some((kept, kept_inside)) => {
                let better = match (inside_home, *kept_inside) {
                    (true, false) => true,
                    (false, true) => false,
                    _ => runtime.executable_path < kept.executable_path,
                };
                if better {
                    *kept = runtime;
                    *kept_inside = inside_home;
                }
            }
        }
    }

    order
        .into_iter()
        .filter_map(|key| best.remove(&key).map(|(runtime, _)| runtime))
        .collect()
}

/// Inspects one `java` binary. Used by both detection and the download command so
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
            scope.spawn(|| match inspect_candidate_with_home(candidate) {
                Ok(runtime) => runtimes.lock().unwrap().push(runtime),
                Err(err) => errors.lock().unwrap().push(err),
            });
        }
    });

    let mut runtimes = dedupe_runtimes(runtimes.into_inner().unwrap());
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
            vendor: None,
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
        assert_eq!(no_arch.vendor, None);
    }

    #[test]
    fn release_file_yields_vendor_from_implementor() {
        let temurin = parse_release_file(
            "IMPLEMENTOR=\"Eclipse Adoptium\"\nJAVA_VERSION=\"21.0.5\"\nIMPLEMENTOR_VERSION=\"Temurin-21.0.5+11\"\n",
        );
        assert_eq!(temurin.vendor.as_deref(), Some("Eclipse Adoptium"));

        let oracle = parse_release_file("IMPLEMENTOR = \"Oracle Corporation\"\n");
        assert_eq!(oracle.vendor.as_deref(), Some("Oracle Corporation"));

        let empty = parse_release_file("IMPLEMENTOR=\"\"\nJAVA_VERSION=\"8\"\n");
        assert_eq!(empty.vendor, None);

        let missing = parse_release_file("JAVA_VERSION=\"8\"\n");
        assert_eq!(missing.vendor, None);
    }

    #[test]
    fn java_home_is_read_from_property_dump() {
        let output = "Property settings:\n    file.encoding = UTF-8\n    java.home = C:\\Program Files\\Java\\jdk-21\n    java.vendor = Oracle\n";
        assert_eq!(
            parse_java_home_property(output),
            Some(PathBuf::from(r"C:\Program Files\Java\jdk-21"))
        );
        assert_eq!(parse_java_home_property("java.home =\n"), None);
        assert_eq!(parse_java_home_property("nothing here"), None);
    }

    #[test]
    fn dedupe_collapses_a_shim_onto_its_real_install() {
        let home = PathBuf::from(r"C:\Program Files\Java\jdk-21");
        let real = runtime(
            r"C:\Program Files\Java\jdk-21\bin\java.exe",
            21,
            Some("x64"),
        );
        let shim = runtime(
            r"C:\Program Files\Common Files\Oracle\Java\javapath\java.exe",
            21,
            None,
        );
        let other = runtime(
            r"C:\Program Files\Java\jdk-17\bin\java.exe",
            17,
            Some("x64"),
        );

        // Shim first: the real install must still win, and order is kept.
        let deduped = dedupe_runtimes(vec![
            (shim, home.clone()),
            (other, PathBuf::from(r"C:\Program Files\Java\jdk-17")),
            (real, home),
        ]);
        let paths: Vec<_> = deduped.iter().map(|r| r.executable_path.as_str()).collect();
        assert_eq!(
            paths,
            [
                r"C:\Program Files\Java\jdk-21\bin\java.exe",
                r"C:\Program Files\Java\jdk-17\bin\java.exe",
            ]
        );
    }

    #[test]
    fn dedupe_keeps_distinct_homes_and_is_deterministic_for_shims() {
        let a = runtime("/opt/a/bin/java", 17, Some("x64"));
        let b = runtime("/opt/b/bin/java", 17, Some("x64"));
        let kept = dedupe_runtimes(vec![
            (b, PathBuf::from("/opt/b")),
            (a, PathBuf::from("/opt/a")),
        ]);
        assert_eq!(kept.len(), 2);

        // Two shims for one home with no real exe listed: smallest path wins.
        let s1 = runtime("/usr/bin/java", 17, None);
        let s2 = runtime("/etc/alternatives/java", 17, None);
        let kept = dedupe_runtimes(vec![
            (s1, PathBuf::from("/usr/lib/jvm/x")),
            (s2, PathBuf::from("/usr/lib/jvm/x")),
        ]);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].executable_path, "/etc/alternatives/java");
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
