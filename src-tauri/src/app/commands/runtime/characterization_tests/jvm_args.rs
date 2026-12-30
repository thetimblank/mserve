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
