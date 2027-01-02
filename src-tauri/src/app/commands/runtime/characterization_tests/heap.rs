//! The heap flags of a start.

use super::*;
use crate::app::commands::runtime::launch_args::{
    describe_ignored_heap_flags, resolve_server_start_args, start_args_with_env,
};
use crate::app::support::ServerFootprint;
use std::fs;
use std::path::Path;

#[test]
fn manual_heap_defaults_and_rounding() {
    let mut config = manual_config();
    config.ram = None;
    assert_eq!(
        args_of(Path::new("."), &config)[..2],
        strings(&["-Xmx4G", "-Xms4G"])
    );
    config.ram = Some(0.1);
    assert_eq!(
        args_of(Path::new("."), &config)[..2],
        strings(&["-Xmx256M", "-Xms256M"])
    );
    config.ram = Some(1.5);
    assert_eq!(
        args_of(Path::new("."), &config)[..2],
        strings(&["-Xmx1536M", "-Xms1536M"])
    );
    // ram_mode is ignored when no auto inputs are passed.
    config.ram_mode = Some("auto".to_string());
    let (_, plan) = resolve_heap(&config, None, &HashMap::new(), "k");
    assert!(plan.is_none());
}

fn plugin_inputs(total_gb: f64, java_major: Option<u32>) -> AutoRamInputs {
    AutoRamInputs {
        footprint: ServerFootprint {
            kind: ServerKind::Plugin,
            plugin_count: 0,
            mod_count: 0,
            max_players: Some(20),
        },
        total_gb,
        java_major,
        lesson: Default::default(),
    }
}

#[test]
fn auto_heap_with_a_custom_gc_flag_passes_only_that_collector() {
    // BUG-004 (fixed): auto RAM used to add -XX:+UseG1GC next to a user's own
    // GC flag, so the JVM got two collectors and refused to start.
    let mut config = manual_config();
    config.ram_mode = Some("auto".to_string());
    config.custom_flags = Some(strings(&["-XX:+UseZGC"]));
    let (heap, _) = resolve_heap(
        &config,
        Some(&plugin_inputs(32.0, Some(21))),
        &HashMap::new(),
        "k",
    );
    let args = resolve_server_start_args(Path::new("."), &config, &heap);
    assert!(!args.contains(&"-XX:+UseG1GC".to_string()), "{args:?}");
    assert!(
        !args
            .iter()
            .any(|arg| arg.starts_with("-XX:G1PeriodicGCInterval")),
        "{args:?}"
    );
    assert!(args.contains(&"-XX:+UseZGC".to_string()), "{args:?}");
}

/// Whether an auto RAM start on Java 21 still asks for G1.
fn auto_start_uses_g1(
    directory: &Path,
    flags: &[&str],
    provider_name: Option<&str>,
    env: &[(&str, &str)],
) -> bool {
    let mut config = manual_config();
    config.ram_mode = Some("auto".to_string());
    config.custom_flags = Some(strings(flags));
    config.provider = provider_name.map(provider);
    let inputs = plugin_inputs(32.0, Some(21));
    let (heap, _) = resolve_heap(&config, Some(&inputs), &HashMap::new(), "k");
    let args = start_args_with_env(directory, &config, &heap, |name| {
        env.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.to_string())
    })
    .args;
    let g1 = args.contains(&"-XX:+UseG1GC".to_string());
    let periodic = args.contains(&"-XX:G1PeriodicGCInterval=60000".to_string());
    assert_eq!(g1, periodic, "{args:?}");
    g1
}

#[test]
fn auto_heap_leaves_out_g1_when_an_argfile_picks_another_collector() {
    // Regression (BUG-037): only the flags as typed were checked, so the
    // JVM got G1 plus the argfile's collector and refused to start.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("user_jvm_args.txt");
    fs::write(&file, "# Memory\r\n-Xss2M -XX:+UseZGC\r\n").unwrap();
    let absolute = format!("@{}", file.display());
    for flag in ["@user_jvm_args.txt", absolute.as_str()] {
        assert!(
            !auto_start_uses_g1(dir.path(), &[flag], None, &[]),
            "{flag}"
        );
    }
}

#[test]
fn auto_heap_leaves_out_g1_when_the_forge_argfile_picks_another_collector() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_args_file(dir.path(), NEOFORGE, "21.1.77");
    fs::write(dir.path().join(file), "-XX:+UseZGC\ncpw.Launcher").unwrap();
    assert!(!auto_start_uses_g1(dir.path(), &[], Some("neoforge"), &[]));
}

#[test]
fn auto_heap_follows_the_collector_in_user_jvm_args() {
    // (BUG-095) The file is passed now, so auto RAM's G1 flags yield to it, and
    // stay when the launch flags pick G1 over it.
    let dir = tempfile::tempdir().unwrap();
    write_args_file(dir.path(), NEOFORGE, "21.1.77");
    fs::write(dir.path().join("user_jvm_args.txt"), "-XX:+UseZGC").unwrap();
    let neoforge = Some("neoforge");
    assert!(!auto_start_uses_g1(dir.path(), &[], neoforge, &[]));
    assert!(auto_start_uses_g1(
        dir.path(),
        &["-XX:+UseG1GC"],
        neoforge,
        &[]
    ));
}

#[test]
fn auto_heap_leaves_out_g1_when_the_environment_picks_another_collector() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("env_args.txt"), "-XX:+UseZGC").unwrap();
    for env in [
        ("JAVA_TOOL_OPTIONS", "-Dnote='a b' -XX:+UseZGC"),
        ("_JAVA_OPTIONS", "-XX:+UseZGC"),
        ("JDK_JAVA_OPTIONS", "-XX:+UseZGC"),
        ("JDK_JAVA_OPTIONS", "@env_args.txt"),
    ] {
        assert!(
            !auto_start_uses_g1(dir.path(), &[], None, &[env]),
            "{env:?}"
        );
    }
}

#[test]
fn auto_heap_leaves_out_g1_when_a_vm_options_file_picks_another_collector() {
    // Regression (BUG-141): Java 17, 21 and 25 refuse to start with both.
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("opts.txt"), "-Xss2M -XX:+UseZGC").unwrap();
    fs::write(dir.path().join("mine.txt"), "-XX:VMOptionsFile=opts.txt").unwrap();
    for flag in ["-XX:VMOptionsFile=opts.txt", "@mine.txt"] {
        assert!(
            !auto_start_uses_g1(dir.path(), &[flag], None, &[]),
            "{flag}"
        );
    }
    let env = [("JAVA_TOOL_OPTIONS", "-XX:VMOptionsFile=opts.txt")];
    assert!(!auto_start_uses_g1(dir.path(), &[], None, &env));
}

#[test]
fn auto_heap_keeps_g1_for_collectors_java_never_sees() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("zgc.txt"), "-XX:+UseZGC").unwrap();
    fs::write(dir.path().join("comment.txt"), "-Xss2M # -XX:+UseZGC").unwrap();
    // Java does not expand an argfile named inside another one.
    fs::write(dir.path().join("nested.txt"), "@zgc.txt").unwrap();
    for flag in ["@comment.txt", "@nested.txt", "@missing.txt", "@"] {
        assert!(auto_start_uses_g1(dir.path(), &[flag], None, &[]), "{flag}");
    }
    // The JVM reads this one itself and has no argfiles.
    let env = [("JAVA_TOOL_OPTIONS", "@zgc.txt")];
    assert!(auto_start_uses_g1(dir.path(), &[], None, &env));
}

#[test]
fn auto_heap_on_old_java_has_no_uncommit_flags() {
    let mut config = manual_config();
    config.ram_mode = Some("auto".to_string());
    for java in [None, Some(11)] {
        let (heap, plan) = resolve_heap(
            &config,
            Some(&plugin_inputs(32.0, java)),
            &HashMap::new(),
            "k",
        );
        assert!(plan.is_some());
        let args = resolve_server_start_args(Path::new("."), &config, &heap);
        assert!(
            !args.iter().any(|arg| arg.contains("G1")),
            "{java:?} {args:?}"
        );
        assert_eq!(args[0], "-Xmx3G");
    }
}

#[test]
fn auto_heap_line_without_cap_has_no_explanation() {
    let mut config = manual_config();
    config.ram_mode = Some("auto".to_string());
    let (heap, plan) = resolve_heap(
        &config,
        Some(&plugin_inputs(32.0, Some(21))),
        &HashMap::new(),
        "k",
    );
    let plan = plan.unwrap();
    assert!(!plan.exceeds_system_cap);
    assert_eq!(
        describe_auto_heap(&plan, &heap),
        "Auto memory: starting at 768 MB and growing up to 3 GB as needed."
    );
}

#[test]
fn ignored_heap_line_lists_every_skipped_flag() {
    assert_eq!(
        describe_ignored_heap_flags(&strings(&["-Xmx8G", "-Xms8G"])).unwrap(),
        "Skipped -Xmx8G -Xms8G from the extra launch flags: memory is set by the server's Memory setting."
    );
}
