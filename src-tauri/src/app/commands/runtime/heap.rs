//! The heap a start uses (manual or auto RAM).

use crate::app::commands::{inspect_java_executable, run_blocking};
use crate::app::support::{
    AutoRamPlan, HeapSettings, Lesson, ServerFootprint, estimate_gb, format_ram_label,
    get_runtime_config, is_auto_ram_mode, learned_target_gb, other_servers_heap_gb,
    plan_auto_ram_for, prepare_lesson, read_footprint, server_key, total_memory_gb,
};
use crate::app::{RuntimeServerConfig, RuntimeState, ServerRuntime};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tauri::State;

/// The disk/OS reads auto RAM needs, done before taking the `processes` lock.
pub(super) struct AutoRamInputs {
    pub(super) footprint: ServerFootprint,
    pub(super) total_gb: f64,
    pub(super) java_major: Option<u32>,
    /// What the last run taught. Only read here: the start saves it with
    /// `commit_lesson` once it has claimed the server.
    pub(super) lesson: Lesson,
}

/// `None` for manual servers (and when total memory can't be read: then the
/// stored manual heap is used rather than a guess).
pub(super) fn read_auto_ram_inputs(
    directory: &Path,
    config: &RuntimeServerConfig,
    java_executable: &str,
) -> Option<AutoRamInputs> {
    if !is_auto_ram_mode(config.ram_mode.as_deref()) {
        return None;
    }
    let provider_name = config
        .provider
        .as_ref()
        .map(|provider| provider.name.as_str())
        .unwrap_or_default();
    let total_gb = total_memory_gb()?;
    let footprint = read_footprint(Some(directory), provider_name, false);
    Some(AutoRamInputs {
        lesson: prepare_lesson(directory, &footprint),
        footprint,
        total_gb,
        java_major: inspect_java_executable(Path::new(java_executable), "server")
            .ok()
            .map(|info| info.major_version),
    })
}

/// Heap flags for one start. Auto mode plans against the heaps of the other
/// servers in `processes` (the start path passes the same lock that publishes
/// this server's reservation, so two auto servers starting together see each
/// other).
pub(super) fn resolve_heap(
    config: &RuntimeServerConfig,
    auto: Option<&AutoRamInputs>,
    processes: &HashMap<String, ServerRuntime>,
    key: &str,
) -> (HeapSettings, Option<AutoRamPlan>) {
    match auto {
        Some(inputs) => {
            let others = other_servers_heap_gb(processes, key);
            let plan = plan_auto_ram_for(
                &inputs.footprint,
                inputs.lesson.target_gb(),
                inputs.total_gb,
                others,
            );
            (HeapSettings::auto(&plan, inputs.java_major), Some(plan))
        }
        None => (
            HeapSettings::fixed(config.ram.unwrap_or(4.0).max(0.25)),
            None,
        ),
    }
}

/// The `system` console line explaining an auto-RAM start.
pub(super) fn describe_auto_heap(plan: &AutoRamPlan, heap: &HeapSettings) -> String {
    let mut line = format!(
        "Auto memory: starting at {} and growing up to {} as needed.",
        format_ram_label(heap.initial_gb),
        format_ram_label(heap.max_gb),
    );
    if plan.exceeds_system_cap {
        line.push_str(&format!(
            " This server would like {}, but this PC can't spare more right now (the system and your other running servers need the rest).",
            format_ram_label(plan.estimate_gb),
        ));
    }
    line
}

/// What auto RAM would give a server right now: the estimate, the machine's
/// cap, and the resulting `-Xmx`. `directory` is optional because the create
/// wizard asks before the server exists; `provider` (a provider name) overrides
/// the one in mserve.json, and `modpack` sizes it as a modpack.
#[tauri::command]
pub(in crate::app) async fn get_auto_ram_plan(
    directory: Option<String>,
    provider: Option<String>,
    modpack: Option<bool>,
    state: State<'_, RuntimeState>,
) -> Result<AutoRamPlan, String> {
    let processes = state.processes.clone();
    run_blocking(move || {
        let directory = directory
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let directory_path = directory
            .as_deref()
            .map(PathBuf::from)
            .filter(|path| path.is_dir());
        let provider_name = provider
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .or_else(|| {
                directory_path
                    .as_deref()
                    .and_then(|path| get_runtime_config(path).ok())
                    .and_then(|config| config.provider)
                    .map(|provider| provider.name)
            })
            .unwrap_or_default();
        let footprint = read_footprint(
            directory_path.as_deref(),
            &provider_name,
            modpack.unwrap_or(false),
        );
        // What past runs taught, as saved (the next start may still move it).
        let learned = directory_path
            .as_deref()
            .and_then(|path| learned_target_gb(path, estimate_gb(&footprint)));
        let total_gb =
            total_memory_gb().ok_or_else(|| "Failed to query system memory.".to_string())?;
        let others = {
            let guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
            other_servers_heap_gb(
                &guard,
                &server_key(directory.as_deref().unwrap_or_default()),
            )
        };
        Ok(plan_auto_ram_for(&footprint, learned, total_gb, others))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::super::launch_args::{
        SplitFlags, describe_ignored_heap_flags, resolve_server_start_args, split_custom_flags,
    };
    use super::super::test_support::config;
    use super::*;
    use crate::app::support::{GC_LOG_FLAG, ServerKind};

    fn plugin_inputs(total_gb: f64) -> AutoRamInputs {
        AutoRamInputs {
            footprint: ServerFootprint {
                kind: ServerKind::Plugin,
                plugin_count: 0,
                mod_count: 0,
                max_players: Some(20),
            },
            total_gb,
            java_major: Some(21),
            lesson: Lesson::default(),
        }
    }

    #[test]
    fn manual_servers_keep_a_fixed_heap() {
        let (heap, plan) = resolve_heap(&config(Some("manual")), None, &HashMap::new(), "a");
        assert!(plan.is_none());
        let args = resolve_server_start_args(Path::new("."), &config(Some("manual")), &heap);
        assert_eq!(
            args,
            vec!["-Xmx4G", "-Xms4G", "-jar", "paper.jar", "--nogui"]
        );
    }

    #[test]
    fn auto_servers_get_an_elastic_heap_with_uncommit() {
        let config = config(Some("auto"));
        let (heap, plan) = resolve_heap(&config, Some(&plugin_inputs(32.0)), &HashMap::new(), "a");
        assert_eq!(plan.unwrap().cap_gb, 3.0);
        let args = resolve_server_start_args(Path::new("."), &config, &heap);
        assert_eq!(
            args,
            vec![
                "-Xmx3G",
                "-Xms768M",
                "-XX:+UseG1GC",
                "-XX:G1PeriodicGCInterval=60000",
                GC_LOG_FLAG,
                "-jar",
                "paper.jar",
                "--nogui"
            ]
        );
    }

    #[test]
    fn auto_servers_aim_for_what_past_runs_taught() {
        let config = config(Some("auto"));
        let mut inputs = plugin_inputs(32.0);
        inputs.lesson = Lesson::with_target(5.5);
        let (heap, plan) = resolve_heap(&config, Some(&inputs), &HashMap::new(), "a");
        let plan = plan.unwrap();
        assert!(plan.learned);
        assert_eq!(heap.max_gb, 5.5);
        assert!(!plan.exceeds_system_cap);
    }

    #[test]
    fn auto_heap_leaves_out_g1_when_extra_flags_pick_another_collector() {
        // Regression (BUG-004): `-XX:+UseG1GC` plus a user `-XX:+UseZGC`
        // made HotSpot exit with "Multiple garbage collectors selected".
        for collector in ["-XX:+UseZGC", "-XX:+UseShenandoahGC", "-XX:+UseParallelGC"] {
            let mut config = config(Some("auto"));
            config.custom_flags = Some(vec![collector.to_string(), "--nogui".to_string()]);
            let (heap, _) = resolve_heap(&config, Some(&plugin_inputs(32.0)), &HashMap::new(), "a");
            let args = resolve_server_start_args(Path::new("."), &config, &heap);
            assert_eq!(
                args,
                vec![
                    "-Xmx3G",
                    "-Xms768M",
                    GC_LOG_FLAG,
                    collector,
                    "-jar",
                    "paper.jar",
                    "--nogui"
                ]
            );
        }
    }

    #[test]
    fn auto_heap_keeps_uncommit_when_extra_flags_pick_g1() {
        let mut config = config(Some("auto"));
        config.custom_flags = Some(vec!["-XX:+UseG1GC".to_string()]);
        let (heap, _) = resolve_heap(&config, Some(&plugin_inputs(32.0)), &HashMap::new(), "a");
        let args = resolve_server_start_args(Path::new("."), &config, &heap);
        assert!(args.contains(&"-XX:G1PeriodicGCInterval=60000".to_string()));
    }

    #[test]
    fn heap_sizes_in_extra_flags_are_skipped_and_explained() {
        let flags = [
            "-Xmx12G",
            "-XX:+UseZGC",
            "-Xms2G",
            "@user_jvm_args.txt",
            "nogui",
        ]
        .map(str::to_string)
        .to_vec();
        assert_eq!(
            split_custom_flags(&flags),
            SplitFlags {
                jvm: vec!["-XX:+UseZGC".into(), "@user_jvm_args.txt".into()],
                server: vec!["nogui".into()],
                ignored_heap: vec!["-Xmx12G".into(), "-Xms2G".into()],
            }
        );
        let line = describe_ignored_heap_flags(&["-Xmx12G".to_string()]).unwrap();
        assert!(line.starts_with("Skipped -Xmx12G"), "{line}");
        assert!(!line.contains('\u{2014}'));
        assert!(describe_ignored_heap_flags(&[]).is_none());
    }

    #[test]
    fn auto_heap_line_explains_a_capped_start() {
        let config = config(Some("auto"));
        let mut inputs = plugin_inputs(6.0);
        inputs.footprint.plugin_count = 30;
        let (heap, plan) = resolve_heap(&config, Some(&inputs), &HashMap::new(), "a");
        let line = describe_auto_heap(&plan.unwrap(), &heap);
        assert!(line.starts_with("Auto memory: starting at"), "{line}");
        assert!(line.contains("would like 4 GB"), "{line}");
        assert!(!line.contains('\u{2014}'));
    }
}
