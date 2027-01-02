//! Builds the Java command line: loader argfiles and the split of the extra flags.

use crate::app::RuntimeServerConfig;
use crate::app::support::{
    HeapSettings, OPTIONS_WITH_SEPARATE_VALUE, OptionSource, collector_family,
    effective_jvm_options, read_user_argfile, selected_collectors,
};
use std::fs;
use std::path::Path;

/// Forge and NeoForge's installers create this for the user's own JVM options.
const USER_JVM_ARGS: &str = "user_jvm_args.txt";

/// Modern Forge/NeoForge servers are not launched with `-jar`; their installer
/// generates a JVM `@argfile` under `libraries/` that wires up the module path.
/// Returns the `@`-prefixed argfile token (relative to the server directory,
/// which is the child's working directory) when one exists.
pub(super) fn resolve_launch_argfile(
    directory: &Path,
    config: &RuntimeServerConfig,
) -> Option<String> {
    let provider = config
        .provider
        .as_ref()
        .map(|provider| provider.name.to_lowercase())
        .unwrap_or_default();

    let vendor_dir = if provider.contains("neoforge") {
        directory
            .join("libraries")
            .join("net")
            .join("neoforged")
            .join("neoforge")
    } else if provider.contains("forge") {
        directory
            .join("libraries")
            .join("net")
            .join("minecraftforge")
            .join("forge")
    } else {
        return None;
    };

    let args_file_name = if cfg!(windows) {
        "win_args.txt"
    } else {
        "unix_args.txt"
    };

    // One subdirectory per installed loader version, normally exactly one.
    // mserve only installs into a fresh directory, so a second folder means the
    // installer was rerun by hand (usually an upgrade) and mserve.json's
    // provider_version is stale. `read_dir` order is unspecified: take the newest.
    let candidate = fs::read_dir(&vendor_dir)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let candidate = entry.path().join(args_file_name);
            candidate
                .is_file()
                .then(|| (entry.file_name().to_string_lossy().into_owned(), candidate))
        })
        .max_by(|(left, _), (right, _)| compare_loader_versions(left, right))?
        .1;

    let relative = candidate.strip_prefix(directory).unwrap_or(&candidate);
    Some(format!("@{}", relative.to_string_lossy()))
}

/// One piece of a loader version folder name, ordered so that a pre-release
/// tag sorts below the release it precedes (`20.4.80-beta` < `20.4.80`) and
/// numbers compare numerically (`47.10.0` > `47.9.0`).
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum VersionSegment<'a> {
    Text(&'a str),
    End,
    Number(u64, &'a str),
}

/// Orders loader version folder names (`1.20.1-47.3.0`, `21.1.77`) from
/// oldest to newest; equal versions fall back to the raw name so the pick
/// never depends on directory order.
fn compare_loader_versions(left: &str, right: &str) -> std::cmp::Ordering {
    fn segments(name: &str) -> impl Iterator<Item = VersionSegment<'_>> {
        name.split(|ch: char| !ch.is_ascii_alphanumeric())
            .map(|segment| match segment.parse() {
                Ok(number) => VersionSegment::Number(number, segment),
                Err(_) => VersionSegment::Text(segment),
            })
            .chain(std::iter::once(VersionSegment::End))
    }
    segments(left)
        .cmp(segments(right))
        .then_with(|| left.cmp(right))
}

/// True for a flag the JVM reads (it must come before `-jar`). Everything else,
/// like `--nogui` or Paper's `-o false`, is an argument for the server itself.
/// Case matters: `-D`/`-X` are Java's, lowercase `-d`/`-x` are not. Java's
/// short `-p` (module path) is left out: Paper uses `-p` for the port.
pub(super) fn is_jvm_flag(flag: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "-X",
        "-D",
        // A JVM argfile, like Forge's `@user_jvm_args.txt`.
        "@",
        "-javaagent:",
        "-agentlib:",
        "-agentpath:",
        "-verbose",
        "-ea:",
        "-da:",
        "-enableassertions",
        "-disableassertions",
        "--add-opens",
        "--add-exports",
        "--add-reads",
        "--add-modules",
        "--enable-native-access",
        "--enable-preview",
        "--illegal-access",
        "--sun-misc-unsafe-memory-access",
        "--module-path",
        "--upgrade-module-path",
        "--patch-module",
        "--limit-modules",
        "--class-path",
    ];
    const EXACT: &[&str] = &[
        "-ea",
        "-da",
        "-esa",
        "-dsa",
        "-server",
        "-client",
        "-cp",
        "-classpath",
    ];
    EXACT.contains(&flag) || PREFIXES.iter().any(|prefix| flag.starts_with(prefix))
}

/// Heap-size options. mserve sets the heap itself (the Memory setting), so
/// these are left out of the launch instead of silently overriding it.
pub(super) fn is_heap_size_flag(flag: &str) -> bool {
    ["-Xmx", "-Xms", "-XX:MaxHeapSize=", "-XX:InitialHeapSize="]
        .iter()
        .any(|prefix| flag.starts_with(prefix))
}

/// The per-server extra flags, sorted for the launch command.
#[derive(Debug, Default, PartialEq)]
pub(super) struct SplitFlags {
    /// JVM options, placed before `-jar`.
    pub(super) jvm: Vec<String>,
    /// Server arguments, placed after the jar.
    pub(super) server: Vec<String>,
    /// Heap sizes left out (see `is_heap_size_flag`).
    pub(super) ignored_heap: Vec<String>,
}

/// Splits the per-server extra flags into JVM options (before `-jar`) and
/// server arguments (after it), keeping each group's order. A JVM option whose
/// value is the next token takes that token with it. Mirrored by
/// `splitCustomFlags` in `src/lib/server-flags-service.ts`.
pub(super) fn split_custom_flags(flags: &[String]) -> SplitFlags {
    let mut split = SplitFlags::default();
    let mut tokens = flags.iter();
    while let Some(flag) = tokens.next() {
        if is_heap_size_flag(flag) {
            split.ignored_heap.push(flag.clone());
        } else if is_jvm_flag(flag) {
            split.jvm.push(flag.clone());
            if OPTIONS_WITH_SEPARATE_VALUE.contains(&flag.as_str())
                && let Some(value) = tokens.next()
            {
                split.jvm.push(value.clone());
            }
        } else {
            split.server.push(flag.clone());
        }
    }
    split
}

pub(super) fn split_config_flags(config: &RuntimeServerConfig) -> SplitFlags {
    split_custom_flags(config.custom_flags.as_deref().unwrap_or_default())
}

/// The `system` console line for heap sizes left out of the extra flags.
pub(super) fn describe_ignored_heap_flags(ignored: &[String]) -> Option<String> {
    describe_skipped_memory(ignored, "the extra launch flags")
}

fn describe_skipped_memory(skipped: &[String], from: &str) -> Option<String> {
    (!skipped.is_empty()).then(|| {
        format!(
            "Skipped {} from {from}: memory is set by the server's Memory setting.",
            skipped.join(" ")
        )
    })
}

/// A heap size option as (whether it is the starting size, its bytes).
fn heap_size(option: &str) -> Option<(bool, u64)> {
    let (initial, size) = [
        ("-Xmx", false),
        ("-XX:MaxHeapSize=", false),
        ("-Xms", true),
        ("-XX:InitialHeapSize=", true),
    ]
    .iter()
    .find_map(|(prefix, initial)| Some((*initial, option.strip_prefix(prefix)?)))?;
    let digits = size.trim_end_matches(|ch: char| ch.is_ascii_alphabetic());
    let shift = match size[digits.len()..].to_ascii_lowercase().as_str() {
        "" => 0,
        "k" => 10,
        "m" => 20,
        "g" => 30,
        "t" => 40,
        _ => return None,
    };
    Some((
        initial,
        digits.parse::<u64>().ok()?.checked_mul(1 << shift)?,
    ))
}

/// Whether a memory option read before mserve's `heap_args` ends up unused.
fn is_overridden_memory_option(option: &str, heap_args: &[String]) -> bool {
    // Percentages only apply when no heap size is given.
    const SIZED_BY_MACHINE: &[&str] = &[
        "-XX:MaxRAM=",
        "-XX:MaxRAMPercentage=",
        "-XX:MinRAMPercentage=",
        "-XX:InitialRAMPercentage=",
        "-XX:MaxRAMFraction=",
        "-XX:MinRAMFraction=",
        "-XX:InitialRAMFraction=",
    ];
    if SIZED_BY_MACHINE
        .iter()
        .any(|prefix| option.starts_with(prefix))
    {
        return true;
    }
    // `-Xms` sets the smallest heap as well as the starting one.
    let option = option.replacen("-XX:MinHeapSize=", "-Xms", 1);
    heap_size(&option).is_some_and(|size| !heap_args.iter().any(|arg| heap_size(arg) == Some(size)))
}

/// The starting or largest heap size Java applies instead of mserve's own, with
/// its bytes. `None` when the server runs with the Memory setting.
fn memory_override<'a>(
    options: &'a [(OptionSource, String)],
    heap_args: &[String],
    initial: bool,
) -> Option<(&'a OptionSource, &'a str, u64)> {
    let (source, option, size) = options.iter().rev().find_map(|(source, option)| {
        let size = heap_size(option).filter(|size| size.0 == initial)?;
        Some((source, option, size))
    })?;
    // The command line's heap sizes are mserve's own (typed ones are skipped).
    let own = *source == OptionSource::CommandLine
        || heap_args.iter().any(|arg| heap_size(arg) == Some(size));
    (!own).then_some((source, option, size.1))
}

/// The console lines for heap sizes Java applies after mserve's own.
fn describe_memory_overrides(
    options: &[(OptionSource, String)],
    heap_args: &[String],
) -> Vec<String> {
    let mut winners: Vec<(&OptionSource, Vec<String>)> = Vec::new();
    for initial in [false, true] {
        let Some((source, option, _)) = memory_override(options, heap_args, initial) else {
            continue;
        };
        match winners.iter_mut().find(|(known, _)| *known == source) {
            Some((_, found)) => found.push(option.to_string()),
            None => winners.push((source, vec![option.to_string()])),
        }
    }
    winners
        .into_iter()
        .map(|(source, found)| {
            let from = match source {
                OptionSource::Variable(name) => format!("the {name} environment variable"),
                OptionSource::ArgFile(file) => format!("{file} in the extra launch flags"),
                OptionSource::CommandLine => "the extra launch flags".to_string(),
            };
            format!(
                "The server's Memory setting is overridden by {} from {from}.",
                found.join(" ")
            )
        })
        .collect()
}

/// What Forge/NeoForge's `user_jvm_args.txt` puts ahead of the memory flags, so
/// that the Memory setting wins over it. `launch_args` are the arguments after
/// those flags; an `@` for the same file is taken out of them.
fn user_jvm_args(
    directory: &Path,
    launch_args: &mut Vec<String>,
    heap_args: &[String],
    env: &impl Fn(&str) -> Option<String>,
    notes: &mut Vec<String>,
) -> Vec<String> {
    let path = directory.join(USER_JVM_ARGS);
    let Some(file) = path
        .is_file()
        .then(|| dunce::canonicalize(&path).ok())
        .flatten()
    else {
        return Vec::new();
    };
    let names_file = |arg: &String| {
        arg.strip_prefix('@').is_some_and(|name| {
            dunce::canonicalize(directory.join(name)).is_ok_and(|named| named == file)
        })
    };
    let options = match read_user_argfile(&path) {
        Ok(options) => options,
        Err(reason) => {
            // Added by hand, it stays where the user put it.
            if !launch_args.iter().any(names_file) {
                notes.push(format!("{reason} It was left out of this start."));
            }
            return Vec::new();
        }
    };
    launch_args.retain(|arg| !names_file(arg));

    // An unlock flag only counts for the options after it.
    let mut before: Vec<String> = launch_args
        .iter()
        .filter(|arg| {
            [
                "-XX:+UnlockExperimentalVMOptions",
                "-XX:+UnlockDiagnosticVMOptions",
                "-XX:+IgnoreUnrecognizedVMOptions",
            ]
            .contains(&arg.as_str())
        })
        .cloned()
        .collect();
    before.push(format!("@{USER_JVM_ARGS}"));

    // A collector picked anywhere else wins: two stop Java from starting.
    let others = effective_jvm_options(directory, launch_args, env);
    let others = selected_collectors(others.iter().map(|(_, option)| option.as_str()));
    if !others.is_empty() {
        let own = effective_jvm_options(directory, &options, |_| None);
        for flag in selected_collectors(own.iter().map(|(_, option)| option.as_str())) {
            if others
                .iter()
                .any(|other| collector_family(other) == collector_family(flag))
            {
                continue;
            }
            before.push(format!("-XX:-{flag}"));
            notes.push(format!(
                "Skipped -XX:+{flag} from {USER_JVM_ARGS}: another garbage collector is already selected."
            ));
        }
    }

    let (memory, rest): (Vec<_>, Vec<_>) = options.into_iter().partition(|option| {
        heap_size(option).is_some() || is_overridden_memory_option(option, heap_args)
    });
    if !rest.is_empty() {
        notes.push(format!(
            "Using the JVM options in {USER_JVM_ARGS}. If Java refuses to start, check that file."
        ));
    }
    let skipped: Vec<String> = memory
        .into_iter()
        .filter(|option| is_overridden_memory_option(option, heap_args))
        .collect();
    notes.extend(describe_skipped_memory(&skipped, USER_JVM_ARGS));
    before
}

/// The Java arguments of one start, and the `system` console lines about them.
pub(super) struct StartArgs {
    pub(super) args: Vec<String>,
    pub(super) notes: Vec<String>,
    /// The largest heap Java really uses, in GB, when an argfile or the
    /// environment overrides the one in `HeapSettings`.
    pub(super) overridden_max_gb: Option<f64>,
}

pub(super) fn resolve_server_start(
    directory: &Path,
    config: &RuntimeServerConfig,
    heap: &HeapSettings,
) -> StartArgs {
    // The child inherits mserve's environment, including Java's option variables.
    start_args_with_env(directory, config, heap, |name| {
        std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
    })
}

pub(super) fn resolve_server_start_args(
    directory: &Path,
    config: &RuntimeServerConfig,
    heap: &HeapSettings,
) -> Vec<String> {
    resolve_server_start(directory, config, heap).args
}

pub(super) fn start_args_with_env(
    directory: &Path,
    config: &RuntimeServerConfig,
    heap: &HeapSettings,
    env: impl Fn(&str) -> Option<String>,
) -> StartArgs {
    let SplitFlags {
        jvm: mut launch_args,
        server: server_flags,
        ..
    } = split_config_flags(config);
    let mut notes = Vec::new();
    let mut before_heap = Vec::new();

    // Forge/NeoForge installations launch through their generated argfile;
    // everything else is a plain executable jar.
    if let Some(argfile) = resolve_launch_argfile(directory, config) {
        launch_args.push(argfile);
        before_heap = user_jvm_args(
            directory,
            &mut launch_args,
            &heap.jvm_args(),
            &env,
            &mut notes,
        );
    } else {
        let file = if config.file.trim().is_empty() {
            "server.jar".to_string()
        } else {
            config.file.trim().to_string()
        };
        launch_args.push("-jar".to_string());
        launch_args.push(file);
    }

    let mut heap = *heap;
    if heap.periodic_uncommit {
        let options =
            effective_jvm_options(directory, &[&before_heap[..], &launch_args].concat(), &env);
        heap.periodic_uncommit = selected_collectors(options.iter().map(|(_, o)| o.as_str()))
            .iter()
            .all(|collector| *collector == "UseG1GC");
    }
    let heap_args = heap.jvm_args();
    let mut args = [before_heap, heap_args.clone(), launch_args].concat();
    let options = effective_jvm_options(directory, &args, &env);
    notes.extend(describe_memory_overrides(&options, &heap_args));
    let overridden_max_gb = memory_override(&options, &heap_args, false)
        .map(|(_, _, bytes)| bytes as f64 / (1u64 << 30) as f64);
    args.extend(server_flags);
    StartArgs {
        args,
        notes,
        overridden_max_gb,
    }
}

pub(super) fn build_server_start_command(
    directory: &Path,
    config: &RuntimeServerConfig,
    java_executable: &str,
    heap: &HeapSettings,
) -> String {
    let args = resolve_server_start_args(directory, config, heap);
    format!("{} {}", java_executable, args.join(" "))
}

#[cfg(test)]
mod tests {
    use super::super::heap::resolve_heap;
    use super::super::test_support::config;
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn jvm_flags_go_before_the_jar_and_server_flags_after() {
        let mut config = config(Some("manual"));
        config.custom_flags = Some(
            [
                "--nogui",
                "-XX:+UseZGC",
                "-Dfile.encoding=UTF-8",
                "--add-opens",
                "java.base/java.lang=ALL-UNNAMED",
                "-o",
                "false",
            ]
            .map(str::to_string)
            .to_vec(),
        );
        let (heap, _) = resolve_heap(&config, None, &HashMap::new(), "a");
        let args = resolve_server_start_args(Path::new("."), &config, &heap);
        assert_eq!(
            args,
            vec![
                "-Xmx4G",
                "-Xms4G",
                "-XX:+UseZGC",
                "-Dfile.encoding=UTF-8",
                "--add-opens",
                "java.base/java.lang=ALL-UNNAMED",
                "-jar",
                "paper.jar",
                "--nogui",
                "-o",
                "false",
            ]
        );
    }

    #[test]
    fn jvm_flag_detection_is_case_sensitive() {
        assert!(is_jvm_flag("-Xss2M"));
        assert!(is_jvm_flag("-javaagent:agent.jar"));
        assert!(is_jvm_flag("--enable-preview"));
        assert!(is_jvm_flag("-ea"));
        // Paper's date format / world options, not Java's.
        assert!(!is_jvm_flag("-d"));
        assert!(!is_jvm_flag("-w"));
        // Paper's port option, not Java's module path.
        assert!(!is_jvm_flag("-p"));
        assert!(!is_jvm_flag("nogui"));
        assert!(!is_jvm_flag("--forceUpgrade"));
    }
}
