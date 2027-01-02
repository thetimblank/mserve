//! `user_jvm_args.txt` and heap sizes that come from outside the Memory setting.

use super::*;
use crate::app::commands::runtime::launch_args::{StartArgs, start_args_with_env};
use std::fs;
use std::path::Path;

fn start_with(directory: &Path, config: &RuntimeServerConfig, env: &[(&str, &str)]) -> StartArgs {
    let (heap, _) = resolve_heap(config, None, &HashMap::new(), "k");
    start_args_with_env(directory, config, &heap, |name| {
        env.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.to_string())
    })
}

/// A Forge server with a 2 GB Memory setting and this `user_jvm_args.txt`.
fn forge_server(
    user_args: &str,
    flags: &[&str],
) -> (tempfile::TempDir, RuntimeServerConfig, String) {
    let dir = tempfile::tempdir().unwrap();
    let args_file = write_args_file(dir.path(), FORGE, "47.2.0");
    fs::write(dir.path().join("user_jvm_args.txt"), user_args).unwrap();
    let mut config = manual_config();
    config.provider = Some(provider("forge"));
    config.custom_flags = Some(strings(flags));
    (dir, config, format!("@{}", args_file.display()))
}

const INSTALLER_FILE: &str = "# Xmx and Xms set the maximum and minimum RAM usage.\n\
     # You can set them to 4 GB with:\n\
     # -Xmx4G\n";

#[test]
fn forge_servers_pass_user_jvm_args_ahead_of_the_memory_flags() {
    // (BUG-095) The file was never passed. The installer's copy is only comments.
    let (dir, config, forge) = forge_server(INSTALLER_FILE, &[]);
    let start = start_with(dir.path(), &config, &[]);
    assert_eq!(
        start.args,
        strings(&["@user_jvm_args.txt", "-Xmx2G", "-Xms2G", &forge])
    );
    assert!(start.notes.is_empty(), "{:?}", start.notes);
}

#[test]
fn user_jvm_args_added_by_hand_is_passed_once() {
    // (BUG-095)
    let (dir, mut config, forge) = forge_server("-Xss2M", &[]);
    let absolute = format!("@{}", dir.path().join("user_jvm_args.txt").display());
    let mut spellings = vec!["@user_jvm_args.txt", "@./user_jvm_args.txt", &absolute];
    if cfg!(windows) {
        spellings.extend(["@.\\user_jvm_args.txt", "@USER_JVM_ARGS.TXT"]);
    }
    for spelling in spellings {
        config.custom_flags = Some(strings(&["-Da=1", spelling]));
        assert_eq!(
            start_with(dir.path(), &config, &[]).args,
            strings(&["@user_jvm_args.txt", "-Xmx2G", "-Xms2G", "-Da=1", &forge]),
            "{spelling}"
        );
    }
}

#[test]
fn only_argfile_launches_add_user_jvm_args() {
    // (BUG-095)
    let (dir, mut config, forge) = forge_server("-Xss2M", &[]);
    fs::remove_file(dir.path().join("user_jvm_args.txt")).unwrap();
    assert_eq!(
        start_with(dir.path(), &config, &[]).args,
        strings(&["-Xmx2G", "-Xms2G", &forge])
    );

    fs::write(dir.path().join("user_jvm_args.txt"), "-Xss2M").unwrap();
    config.provider = Some(provider("paper"));
    assert_eq!(
        start_with(dir.path(), &config, &[]).args,
        strings(&["-Xmx2G", "-Xms2G", "-jar", "server.jar"])
    );
}

#[test]
fn memory_limits_in_user_jvm_args_are_said_to_be_skipped() {
    // (BUG-095)
    let (dir, config, _) = forge_server(
        "-Xmx8G\n-Xms2G # the setting\n-XX:MaxRAMPercentage=80\n",
        &[],
    );
    assert_eq!(
        start_with(dir.path(), &config, &[]).notes,
        [
            "Skipped -Xmx8G -XX:MaxRAMPercentage=80 from user_jvm_args.txt: memory is set by the server's Memory setting."
        ]
    );

    let (dir, config, _) = forge_server("-XX:MaxHeapSize=2048m -Xss2M", &[]);
    assert_eq!(
        start_with(dir.path(), &config, &[]).notes,
        ["Using the JVM options in user_jvm_args.txt. If Java refuses to start, check that file."]
    );
}

#[test]
fn a_collector_picked_elsewhere_turns_off_the_one_in_user_jvm_args() {
    // (BUG-095) Two collectors stop the JVM from starting.
    let skipped = "Skipped -XX:+UseZGC from user_jvm_args.txt: another garbage collector is already selected.";

    let (dir, config, forge) = forge_server("-XX:+UseZGC", &["-XX:+UseG1GC"]);
    let start = start_with(dir.path(), &config, &[]);
    assert_eq!(
        start.args,
        strings(&[
            "@user_jvm_args.txt",
            "-XX:-UseZGC",
            "-Xmx2G",
            "-Xms2G",
            "-XX:+UseG1GC",
            &forge
        ])
    );
    assert!(start.notes.iter().any(|line| line == skipped));

    let (dir, config, _) = forge_server("-XX:+UseZGC", &[]);
    for name in ["JDK_JAVA_OPTIONS", "JAVA_TOOL_OPTIONS", "_JAVA_OPTIONS"] {
        let start = start_with(dir.path(), &config, &[(name, "-XX:+UseSerialGC")]);
        assert_eq!(start.args[1], "-XX:-UseZGC", "{name}");
    }
    // The same collector twice is fine.
    let start = start_with(dir.path(), &config, &[("_JAVA_OPTIONS", "-XX:+UseZGC")]);
    assert!(!start.args.contains(&"-XX:-UseZGC".to_string()));
}

#[test]
fn a_collector_clash_through_a_vm_options_file_is_found_too() {
    // Regression (BUG-141): Java reads a `-XX:VMOptionsFile` like typed options.
    let options_file = "-XX:VMOptionsFile=opts.txt";

    let (dir, config, _) = forge_server(options_file, &["-XX:+UseG1GC"]);
    fs::write(dir.path().join("opts.txt"), "-XX:+UseZGC").unwrap();
    let start = start_with(dir.path(), &config, &[]);
    assert_eq!(start.args[1], "-XX:-UseZGC");

    let (dir, config, _) = forge_server("-XX:+UseZGC", &[options_file]);
    fs::write(dir.path().join("opts.txt"), "-XX:+UseG1GC").unwrap();
    let start = start_with(dir.path(), &config, &[]);
    assert_eq!(start.args[1], "-XX:-UseZGC");
}

#[test]
fn an_unlock_flag_from_the_launch_flags_still_covers_user_jvm_args() {
    // (BUG-095) Java wants the unlock ahead of the option it unlocks.
    let unlock = "-XX:+UnlockExperimentalVMOptions";
    let (dir, config, _) = forge_server("-XX:G1NewSizePercent=30", &[unlock, "@user_jvm_args.txt"]);
    assert_eq!(
        start_with(dir.path(), &config, &[]).args[..3],
        strings(&[unlock, "@user_jvm_args.txt", "-Xmx2G"])
    );
}

#[test]
fn a_user_jvm_args_java_cannot_start_with_is_left_out_with_a_reason() {
    // (BUG-095) It was ignored before, so it must not stop the server now.
    let (dir, mut config, forge) = forge_server("\u{feff}-Xss2M", &[]);
    let start = start_with(dir.path(), &config, &[]);
    assert_eq!(start.args, strings(&["-Xmx2G", "-Xms2G", &forge]));
    assert_eq!(start.notes.len(), 1, "{:?}", start.notes);
    assert!(start.notes[0].contains("byte order mark"));
    assert!(start.notes[0].ends_with("It was left out of this start."));

    // Added by hand, it stays where the user put it.
    config.custom_flags = Some(strings(&["@user_jvm_args.txt"]));
    let start = start_with(dir.path(), &config, &[]);
    assert_eq!(
        start.args,
        strings(&["-Xmx2G", "-Xms2G", "@user_jvm_args.txt", &forge])
    );
    assert!(start.notes.is_empty(), "{:?}", start.notes);
}

#[test]
fn heap_sizes_that_beat_the_memory_setting_are_named() {
    // (BUG-094)
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("mine.txt"), "-Xmx8G\n-Xss2M\n").unwrap();
    let mut config = manual_config();

    config.custom_flags = Some(strings(&["@mine.txt"]));
    assert_eq!(
        start_with(dir.path(), &config, &[]).notes,
        [
            "The server's Memory setting is overridden by -Xmx8G from @mine.txt in the extra launch flags."
        ]
    );

    // `_JAVA_OPTIONS` is read last, so it also beats the argfile.
    let env = [("_JAVA_OPTIONS", "-XX:MaxHeapSize=6g -Xms1G")];
    assert_eq!(
        start_with(dir.path(), &config, &env).notes,
        [
            "The server's Memory setting is overridden by -XX:MaxHeapSize=6g -Xms1G from the _JAVA_OPTIONS environment variable."
        ]
    );
}

#[test]
fn the_heap_size_that_beats_the_memory_setting_is_recorded() {
    // (BUG-131) Telemetry and auto RAM used the Memory setting's size.
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("mine.txt"), "-Xmx3g").unwrap();
    let mut config = manual_config();
    for (value, gb) in [
        ("-Xmx8G", 8.0),
        ("-Xmx1536m", 1.5),
        ("-XX:MaxHeapSize=1048576K", 1.0),
        ("-Xmx536870912", 0.5),
        ("-Xmx1t", 1024.0),
        ("-Xmx9G -Xmx5G", 5.0),
    ] {
        let start = start_with(dir.path(), &config, &[("_JAVA_OPTIONS", value)]);
        assert_eq!(start.overridden_max_gb, Some(gb), "{value}");
    }

    // The same size, a starting size, or a percentage leave the setting in force.
    for value in ["-Xmx2048M", "-Xms1G", "-XX:MaxRAMPercentage=50", ""] {
        let start = start_with(dir.path(), &config, &[("_JAVA_OPTIONS", value)]);
        assert_eq!(start.overridden_max_gb, None, "{value}");
    }
    // Java reads this one before mserve's flags.
    let start = start_with(dir.path(), &config, &[("JAVA_TOOL_OPTIONS", "-Xmx8G")]);
    assert_eq!(start.overridden_max_gb, None);

    config.custom_flags = Some(strings(&["@mine.txt"]));
    let start = start_with(dir.path(), &config, &[]);
    assert_eq!(start.overridden_max_gb, Some(3.0));
}

#[test]
fn heap_sizes_in_a_vm_options_file_are_found() {
    // (BUG-131) The cases match what Java 17, 21 and 25 do.
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("vm opts.txt"), "-Dnote=\"a b\"\n-Xmx8G\n").unwrap();
    fs::write(
        dir.path().join("mine.txt"),
        "\"-XX:VMOptionsFile=vm opts.txt\"",
    )
    .unwrap();
    let mut config = manual_config();
    let flag = "-XX:VMOptionsFile=vm opts.txt";

    for (typed, from) in [
        (flag, "-XX:VMOptionsFile=vm opts.txt"),
        ("@mine.txt", "@mine.txt"),
    ] {
        config.custom_flags = Some(strings(&[typed]));
        let start = start_with(dir.path(), &config, &[]);
        assert_eq!(start.overridden_max_gb, Some(8.0), "{typed}");
        assert_eq!(
            start.notes,
            [format!(
                "The server's Memory setting is overridden by -Xmx8G from {from} in the extra launch flags."
            )]
        );
        assert!(start.args.contains(&typed.to_string()), "{:?}", start.args);
    }

    // The JVM opens the file where the variable is read: after or before the flags.
    config.custom_flags = None;
    let value = "'-XX:VMOptionsFile=vm opts.txt'";
    let start = start_with(dir.path(), &config, &[("_JAVA_OPTIONS", value)]);
    assert_eq!(start.overridden_max_gb, Some(8.0));
    assert!(start.notes[0].contains("the _JAVA_OPTIONS environment variable"));
    for name in ["JAVA_TOOL_OPTIONS", "JDK_JAVA_OPTIONS"] {
        let start = start_with(dir.path(), &config, &[(name, value)]);
        assert_eq!(start.overridden_max_gb, None, "{name}");
        assert!(start.notes.is_empty(), "{:?}", start.notes);
    }

    // Java says what is wrong with a file it can't read.
    config.custom_flags = Some(strings(&["-XX:VMOptionsFile=missing.txt"]));
    let start = start_with(dir.path(), &config, &[]);
    assert_eq!(start.overridden_max_gb, None);
    assert!(start.notes.is_empty(), "{:?}", start.notes);
}

#[test]
fn heap_sizes_that_lose_or_match_the_memory_setting_are_not_mentioned() {
    // (BUG-094) Java reads these before mserve's flags, or they change nothing.
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("same.txt"), "-Xmx2048M -Xms2g").unwrap();
    let mut config = manual_config();
    config.custom_flags = Some(strings(&["@same.txt"]));
    for env in [
        ("JDK_JAVA_OPTIONS", "-Xmx8G -Xms8G"),
        ("JAVA_TOOL_OPTIONS", "-Xmx8G -Xms8G"),
        ("_JAVA_OPTIONS", "-Xmx2G"),
        // Only applies when no heap size is given.
        ("_JAVA_OPTIONS", "-XX:MaxRAMPercentage=80"),
    ] {
        let notes = start_with(dir.path(), &config, &[env]).notes;
        assert!(notes.is_empty(), "{env:?} {notes:?}");
    }
}
