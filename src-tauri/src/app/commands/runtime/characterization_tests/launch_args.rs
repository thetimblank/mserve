//! Loader argfiles, the extra flags and the start command.

use super::*;
use crate::app::commands::runtime::launch_args::{
    SplitFlags, build_server_start_command, is_heap_size_flag, is_jvm_flag, resolve_launch_argfile,
    split_config_flags, split_custom_flags,
};
use std::fs;
use std::path::Path;

#[test]
fn forge_and_neoforge_launch_through_their_argfile() {
    let dir = tempfile::tempdir().unwrap();
    let forge_file = write_args_file(dir.path(), FORGE, "1.20.1-47.2.0");
    let neo_file = write_args_file(dir.path(), NEOFORGE, "21.1.1");

    let mut config = manual_config();
    config.provider = Some(provider("Forge"));
    assert_eq!(
        resolve_launch_argfile(dir.path(), &config),
        Some(format!("@{}", forge_file.to_string_lossy()))
    );

    config.provider = Some(provider("NeoForge"));
    assert_eq!(
        resolve_launch_argfile(dir.path(), &config),
        Some(format!("@{}", neo_file.to_string_lossy()))
    );
}

#[test]
fn argfile_is_ignored_for_other_providers_or_when_missing() {
    let dir = tempfile::tempdir().unwrap();
    write_args_file(dir.path(), FORGE, "47.2.0");

    let mut config = manual_config();
    assert_eq!(resolve_launch_argfile(dir.path(), &config), None);
    config.provider = Some(provider("paper"));
    assert_eq!(resolve_launch_argfile(dir.path(), &config), None);
    // NeoForge looks only in its own vendor folder.
    config.provider = Some(provider("neoforge"));
    assert_eq!(resolve_launch_argfile(dir.path(), &config), None);

    // A version folder without the args file doesn't count.
    let empty = tempfile::tempdir().unwrap();
    fs::create_dir_all(
        empty
            .path()
            .join("libraries/net/minecraftforge/forge/47.2.0"),
    )
    .unwrap();
    config.provider = Some(provider("forge"));
    assert_eq!(resolve_launch_argfile(empty.path(), &config), None);
}

#[test]
fn argfile_skips_version_folders_without_an_args_file() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(
        dir.path()
            .join("libraries/net/minecraftforge/forge/0-broken"),
    )
    .unwrap();
    let good = write_args_file(dir.path(), FORGE, "47.2.0");
    let mut config = manual_config();
    config.provider = Some(provider("forge"));
    assert_eq!(
        resolve_launch_argfile(dir.path(), &config),
        Some(format!("@{}", good.to_string_lossy()))
    );
}

// BUG-022: rerunning the installer by hand leaves the old version folder
// behind, and mserve.json may still record the old version.
#[test]
fn argfile_picks_the_newest_installed_loader_version() {
    let dir = tempfile::tempdir().unwrap();
    write_args_file(dir.path(), FORGE, "1.20.1-47.2.0");
    let newer = write_args_file(dir.path(), FORGE, "1.20.1-47.3.0");
    let mut config = manual_config();
    let mut forge = provider("forge");

    for recorded in ["47.3.0", "47.2.0", ""] {
        forge.provider_version = recorded.to_string();
        config.provider = Some(forge.clone());
        assert_eq!(
            resolve_launch_argfile(dir.path(), &config),
            Some(format!("@{}", newer.to_string_lossy())),
            "recorded version {recorded:?}"
        );
    }

    // Versions compare numerically: 47.10.0 is newer than 47.3.0.
    let numeric = write_args_file(dir.path(), FORGE, "1.20.1-47.10.0");
    assert_eq!(
        resolve_launch_argfile(dir.path(), &config),
        Some(format!("@{}", numeric.to_string_lossy()))
    );
}

#[test]
fn argfile_ranks_a_neoforge_release_above_its_beta() {
    let dir = tempfile::tempdir().unwrap();
    write_args_file(dir.path(), NEOFORGE, "20.4.80-beta");
    let release = write_args_file(dir.path(), NEOFORGE, "20.4.80");
    write_args_file(dir.path(), NEOFORGE, "20.4.9");
    let mut config = manual_config();
    config.provider = Some(provider("neoforge"));
    assert_eq!(
        resolve_launch_argfile(dir.path(), &config),
        Some(format!("@{}", release.to_string_lossy()))
    );

    // A newer beta still beats an older release.
    let beta = write_args_file(dir.path(), NEOFORGE, "20.4.81-beta");
    assert_eq!(
        resolve_launch_argfile(dir.path(), &config),
        Some(format!("@{}", beta.to_string_lossy()))
    );
}

#[test]
fn argfile_replaces_dash_jar_in_the_launch() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_args_file(dir.path(), FORGE, "47.2.0");
    let mut config = manual_config();
    config.provider = Some(provider("forge"));
    config.custom_flags = Some(strings(&["@user_jvm_args.txt", "nogui"]));
    assert_eq!(
        args_of(dir.path(), &config),
        vec![
            "-Xmx2G".to_string(),
            "-Xms2G".to_string(),
            "@user_jvm_args.txt".to_string(),
            format!("@{}", file.to_string_lossy()),
            "nogui".to_string(),
        ]
    );
}

#[test]
fn separate_value_options_take_the_next_token_only_in_their_bare_form() {
    let split = split_custom_flags(&strings(&[
        "-cp",
        "lib/*",
        "--add-opens=java.base/java.lang=ALL-UNNAMED",
        "nogui",
        "--add-modules",
    ]));
    assert_eq!(
        split,
        SplitFlags {
            jvm: strings(&[
                "-cp",
                "lib/*",
                "--add-opens=java.base/java.lang=ALL-UNNAMED",
                "--add-modules",
            ]),
            server: strings(&["nogui"]),
            ignored_heap: vec![],
        }
    );
}

#[test]
fn a_separate_value_option_swallows_a_following_server_flag() {
    // The value token is taken whatever it looks like.
    let split = split_custom_flags(&strings(&["--add-opens", "--nogui"]));
    assert_eq!(split.jvm, strings(&["--add-opens", "--nogui"]));
    assert!(split.server.is_empty());
}

#[test]
fn heap_flag_detection_covers_xx_forms_but_not_other_x_flags() {
    for flag in [
        "-Xmx1G",
        "-Xms512M",
        "-XX:MaxHeapSize=1g",
        "-XX:InitialHeapSize=1g",
    ] {
        assert!(is_heap_size_flag(flag), "{flag}");
    }
    for flag in [
        "-Xss1M",
        "-XX:+UseG1GC",
        "-XX:MaxRAMPercentage=50",
        "-xmx1G",
    ] {
        assert!(!is_heap_size_flag(flag), "{flag}");
    }
    let split = split_custom_flags(&strings(&["-XX:MaxHeapSize=1g", "-XX:MaxRAMPercentage=50"]));
    assert_eq!(split.ignored_heap, strings(&["-XX:MaxHeapSize=1g"]));
    assert_eq!(split.jvm, strings(&["-XX:MaxRAMPercentage=50"]));
}

#[test]
fn jvm_flag_prefixes_and_exact_matches() {
    for flag in [
        "-verbose:gc",
        "-ea:com.example...",
        "-da:com.example...",
        "-esa",
        "-dsa",
        "-server",
        "-client",
        "-classpath",
        "-agentlib:jdwp=transport=dt_socket",
        "-agentpath:/x.so",
        "--illegal-access=permit",
        "--sun-misc-unsafe-memory-access=allow",
        "--class-path",
        "@args.txt",
    ] {
        assert!(is_jvm_flag(flag), "{flag}");
    }
    for flag in ["-o", "--port", "--universe", "-eax", "nogui", "", "-"] {
        assert!(!is_jvm_flag(flag), "{flag}");
    }
}

#[test]
fn empty_and_missing_flags_split_to_nothing() {
    assert_eq!(split_custom_flags(&[]), SplitFlags::default());
    let mut config = manual_config();
    config.custom_flags = None;
    assert_eq!(split_config_flags(&config), SplitFlags::default());
}

#[test]
fn jar_name_is_trimmed_and_defaults_to_server_jar() {
    let mut config = manual_config();
    config.file = "   ".to_string();
    assert_eq!(
        args_of(Path::new("."), &config),
        strings(&["-Xmx2G", "-Xms2G", "-jar", "server.jar"])
    );
    config.file = "  paper-1.21.jar ".to_string();
    assert_eq!(
        args_of(Path::new("."), &config),
        strings(&["-Xmx2G", "-Xms2G", "-jar", "paper-1.21.jar"])
    );
    // A jar name with a space stays one argument.
    config.file = "my server.jar".to_string();
    assert_eq!(
        args_of(Path::new("."), &config).last().unwrap(),
        "my server.jar"
    );
}

#[test]
fn start_command_is_java_plus_space_joined_args() {
    let mut config = manual_config();
    config.custom_flags = Some(strings(&["-Dx=1", "nogui"]));
    let (heap, _) = resolve_heap(&config, None, &HashMap::new(), "k");
    assert_eq!(
        build_server_start_command(Path::new("."), &config, "C:/Java/bin/java.exe", &heap),
        "C:/Java/bin/java.exe -Xmx2G -Xms2G -Dx=1 -jar server.jar nogui"
    );
    // No quoting: a path with spaces is not escaped in the display string.
    assert_eq!(
        build_server_start_command(
            Path::new("."),
            &manual_config(),
            "C:/Program Files/java",
            &heap
        ),
        "C:/Program Files/java -Xmx2G -Xms2G -jar server.jar"
    );
}

#[test]
fn pinned_java_wins_then_the_passed_one_then_an_error() {
    let mut config = manual_config();
    config.java_installation = Some("  C:/pinned/java.exe ".to_string());
    assert_eq!(
        resolve_java_executable(&config, Some("C:/other/java.exe")).unwrap(),
        "C:/pinned/java.exe"
    );

    config.java_installation = Some("   ".to_string());
    assert_eq!(
        resolve_java_executable(&config, Some(" C:/other/java.exe ")).unwrap(),
        "C:/other/java.exe"
    );

    assert_eq!(
        resolve_java_executable(&config, Some("  ")).unwrap_err(),
        "No Java runtime is available for this server. Open the Java guide to install Java."
    );
    config.java_installation = None;
    assert_eq!(
        resolve_java_executable(&config, None).unwrap_err(),
        NO_JAVA_ERROR
    );
}

#[test]
fn java_executable_must_be_an_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    let java = dir.path().join("java.exe");
    fs::write(&java, "").unwrap();
    assert!(ensure_java_executable_exists(&java.to_string_lossy()).is_ok());

    let folder = dir.path().to_string_lossy().to_string();
    assert_eq!(
        ensure_java_executable_exists(&folder).unwrap_err(),
        format!(
            "Java executable was not found at \"{folder}\". Re-detect Java or pick another runtime in settings."
        )
    );
    assert!(ensure_java_executable_exists("java").is_err());
}
