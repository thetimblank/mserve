//! Characterization tests for `commands/runtime.rs`: they pin the launch
//! command builder, the port/reservation bookkeeping and the stop helpers as
//! they behave today, so a later change can't silently alter them. Tests
//! ending in `_current_behaviour_possible_bug` pin behaviour recorded in
//! docs/quality/BUGS.md; flip them when fixing it.
//!
//! Not covered: every function that takes a `tauri::AppHandle` (start, stop,
//! sleep, restart, force kill, delete, external adoption). They need the
//! concrete Wry runtime and a real JVM; see the e2e matrix for those paths.

use super::*;
use crate::app::MserveProvider;
use crate::app::support::ServerKind;
use std::sync::atomic::{AtomicBool, Ordering};

fn provider(name: &str) -> MserveProvider {
    MserveProvider {
        name: name.to_string(),
        file: "server.jar".to_string(),
        download_url: None,
        provider_version: "  123  ".to_string(),
        minecraft_version: "1.21.4".to_string(),
        jdk_versions: vec![21],
        supported_telemetry: vec![],
        stable: true,
    }
}

fn manual_config() -> RuntimeServerConfig {
    RuntimeServerConfig {
        file: "server.jar".to_string(),
        ram: Some(2.0),
        ram_mode: Some("manual".to_string()),
        ..Default::default()
    }
}

fn args_of(directory: &Path, config: &RuntimeServerConfig) -> Vec<String> {
    let (heap, _) = resolve_heap(config, None, &HashMap::new(), "k");
    resolve_server_start_args(directory, config, &heap)
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_string()).collect()
}

fn runtime_with(
    key: &str,
    host: &str,
    port: u16,
    state: LifecycleState,
) -> (String, ServerRuntime) {
    let mut runtime = new_runtime(
        format!("C:/servers/{key}"),
        key,
        &manual_config(),
        host.to_string(),
        port,
        1,
        state,
    );
    runtime.listen_ip = host.parse().unwrap_or(ALL_INTERFACES);
    (key.to_string(), runtime)
}

fn ip(value: &str) -> IpAddr {
    value.parse().unwrap()
}

const ARGS_FILE: &str = if cfg!(windows) {
    "win_args.txt"
} else {
    "unix_args.txt"
};

fn write_args_file(directory: &Path, vendor: &[&str], version: &str) -> PathBuf {
    let mut relative = PathBuf::from("libraries");
    for part in vendor {
        relative.push(part);
    }
    relative.push(version);
    relative.push(ARGS_FILE);
    let absolute = directory.join(&relative);
    fs::create_dir_all(absolute.parent().unwrap()).unwrap();
    fs::write(&absolute, "-cp x").unwrap();
    relative
}

const FORGE: &[&str] = &["net", "minecraftforge", "forge"];
const NEOFORGE: &[&str] = &["net", "neoforged", "neoforge"];

// ---------------------------------------------------------------------------
// resolve_launch_argfile
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// Flag splitting
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// resolve_server_start_args / build_server_start_command / resolve_heap
// ---------------------------------------------------------------------------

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
    });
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

// ---------------------------------------------------------------------------
// Java resolution
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// Provider-derived settings
// ---------------------------------------------------------------------------

#[test]
fn proxy_detection_and_shutdown_commands_by_provider_name() {
    let cases: &[(&str, bool, &[&str])] = &[
        ("velocity", true, &["shutdown", "end", "stop"]),
        ("Velocity-CTD", true, &["shutdown", "end", "stop"]),
        ("bungeecord", true, &["end"]),
        ("Waterfall", true, &["end"]),
        ("paper", false, &["stop", "minecraft:stop"]),
        ("Purpur", false, &["stop", "minecraft:stop"]),
        ("spigot", false, &["stop", "minecraft:stop"]),
        ("folia", false, &["stop", "minecraft:stop"]),
        ("vanilla", false, &["stop"]),
        ("fabric", false, &["stop"]),
        ("forge", false, &["stop"]),
        ("neoforge", false, &["stop"]),
        ("", false, &["stop"]),
    ];
    for (name, is_proxy, commands) in cases {
        let mut config = manual_config();
        config.provider = Some(provider(name));
        assert_eq!(provider_is_proxy(&config), *is_proxy, "{name}");
        assert_eq!(shutdown_commands_for(&config), *commands, "{name}");
    }
    let config = manual_config();
    assert!(!provider_is_proxy(&config));
    assert_eq!(shutdown_commands_for(&config), &["stop"]);
}

#[test]
fn server_id_falls_back_to_the_key() {
    let mut config = manual_config();
    assert_eq!(resolve_server_id(&config, "c:/srv"), "c:/srv");
    config.id = Some("   ".to_string());
    assert_eq!(resolve_server_id(&config, "c:/srv"), "c:/srv");
    config.id = Some(" abc ".to_string());
    // A non-blank id is used untrimmed.
    assert_eq!(resolve_server_id(&config, "c:/srv"), " abc ");
}

#[test]
fn new_runtime_fills_defaults_from_config() {
    let mut config = manual_config();
    config.provider = Some(provider("velocity"));
    config.id = Some("srv-1".to_string());
    let runtime = new_runtime(
        "C:/srv".to_string(),
        "c:/srv",
        &config,
        "127.0.0.1".to_string(),
        25577,
        9,
        LifecycleState::RunningExternal,
    );
    assert_eq!(runtime.directory, "C:/srv");
    assert_eq!(runtime.state, LifecycleState::RunningExternal);
    assert_eq!(runtime.generation, 9);
    assert_eq!(runtime.server_port, 25577);
    assert!(runtime.is_proxy);
    assert_eq!(runtime.shutdown_commands, &["shutdown", "end", "stop"]);
    assert_eq!(runtime.server_id, "srv-1");
    assert_eq!(runtime.configured_ram, Some(2.0));
    assert_eq!(runtime.provider_version.as_deref(), Some("123"));
    assert_eq!(runtime.tps_state, TpsCommandState::Unknown);
    assert!(runtime.child.is_none() && runtime.pid.is_none() && runtime.rcon.is_none());
    assert!(runtime.java_executable.is_none());
    assert!(!runtime.stop_requested && !runtime.auto_restart && !runtime.sleep_enabled);
    assert_eq!(runtime.sleep_idle_minutes, 15);
    assert_eq!(runtime.sleep_motd, default_sleep_motd());
    assert_eq!(
        default_sleep_motd(),
        crate::app::support::DEFAULT_SLEEP_MOTD
    );
}

// ---------------------------------------------------------------------------
// Port bookkeeping
// ---------------------------------------------------------------------------

#[test]
fn port_claims_need_same_host_port_active_state_and_another_key() {
    let processes: HashMap<String, ServerRuntime> = [
        runtime_with("a", "127.0.0.1", 25565, LifecycleState::Online),
        runtime_with("b", "127.0.0.1", 25566, LifecycleState::Crashed),
        runtime_with("c", "127.0.0.1", 25567, LifecycleState::Sleeping),
    ]
    .into_iter()
    .collect();

    assert!(is_port_claimed(&processes, ip("127.0.0.1"), 25565, "x"));
    // Own key, inactive state, other address, other port: not claimed.
    assert!(!is_port_claimed(&processes, ip("127.0.0.1"), 25565, "a"));
    assert!(!is_port_claimed(&processes, ip("127.0.0.1"), 25566, "x"));
    assert!(!is_port_claimed(&processes, ip("10.0.0.2"), 25565, "x"));
    assert!(!is_port_claimed(&processes, ip("127.0.0.1"), 25568, "x"));
    // A sleeping server still holds its port.
    assert!(is_port_claimed(&processes, ip("127.0.0.1"), 25567, "x"));
}

#[test]
fn next_available_port_skips_active_ports_on_any_host() {
    // A server without a server-ip needs its port free on every address.
    let processes: HashMap<String, ServerRuntime> = [
        runtime_with("a", "127.0.0.1", 25565, LifecycleState::Online),
        runtime_with("b", "10.0.0.2", 25566, LifecycleState::Starting),
        runtime_with("c", "127.0.0.1", 25567, LifecycleState::Offline),
    ]
    .into_iter()
    .collect();

    assert_eq!(
        find_next_available_port(&processes, ALL_INTERFACES, 25565, "x", |_| true),
        Some(25567)
    );
    assert_eq!(
        find_next_available_port(&processes, ALL_INTERFACES, 25565, "a", |_| true),
        Some(25565)
    );
    assert_eq!(
        find_next_available_port(&processes, ALL_INTERFACES, 30000, "x", |_| true),
        Some(30000)
    );
    assert_eq!(
        find_next_available_port(&HashMap::new(), ALL_INTERFACES, 1, "x", |_| true),
        Some(1)
    );
    assert_eq!(
        find_next_available_port(&HashMap::new(), ALL_INTERFACES, u16::MAX, "x", |_| true),
        Some(u16::MAX)
    );
}

#[test]
fn next_available_port_returns_none_when_every_port_up_to_65535_is_claimed() {
    // BUG-031: when every port from the start up to 65535 is taken, the search
    // must not hand out the claimed 65535.
    let processes: HashMap<String, ServerRuntime> = [
        runtime_with("a", "127.0.0.1", 65534, LifecycleState::Online),
        runtime_with("b", "127.0.0.1", 65535, LifecycleState::Online),
    ]
    .into_iter()
    .collect();
    assert!(is_port_claimed(&processes, ip("127.0.0.1"), 65535, "x"));
    assert_eq!(
        find_next_available_port(&processes, ip("127.0.0.1"), 65534, "x", |_| true),
        None
    );
    // 65535 itself is still handed out when it is free.
    assert_eq!(
        find_next_available_port(&processes, ip("127.0.0.1"), 65534, "b", |_| true),
        Some(65535)
    );
}

#[test]
fn a_game_server_moves_to_the_next_free_port_when_its_port_is_claimed() {
    let processes: HashMap<String, ServerRuntime> = [runtime_with(
        "a",
        "127.0.0.1",
        25565,
        LifecycleState::Online,
    )]
    .into_iter()
    .collect();
    assert_eq!(
        resolve_start_port(&processes, ip("127.0.0.1"), 25565, "b", false, |_| true),
        Ok(25566)
    );
    assert_eq!(
        resolve_start_port(&processes, ip("127.0.0.1"), 25570, "b", false, |_| true),
        Ok(25570)
    );
}

#[test]
fn a_proxy_start_on_a_claimed_port_is_refused_instead_of_reassigned() {
    // BUG-014: proxies bind from velocity.toml / config.yml, so a reassigned
    // port written to server.properties and mserve.json was never used and
    // left the readiness probe watching the wrong port.
    let processes: HashMap<String, ServerRuntime> = [runtime_with(
        "backend",
        "127.0.0.1",
        25565,
        LifecycleState::Online,
    )]
    .into_iter()
    .collect();
    let error = resolve_start_port(&processes, ip("127.0.0.1"), 25565, "proxy", true, |_| true)
        .expect_err("a proxy must not be moved to another port");
    assert!(error.contains("25565"), "{error}");
    assert!(
        !error.contains('\u{2014}'),
        "no em dash in UI copy: {error}"
    );
    // A free port is kept as configured.
    assert_eq!(
        resolve_start_port(&processes, ip("127.0.0.1"), 25577, "proxy", true, |_| true),
        Ok(25577)
    );
}

#[test]
fn an_unpinned_server_conflicts_with_its_port_on_every_address() {
    // BUG-040: "every interface" was compared as plain 127.0.0.1, so a sibling
    // pinned to another address never counted as a conflict.
    let processes: HashMap<String, ServerRuntime> = [
        runtime_with("lan", "10.0.0.2", 25565, LifecycleState::Online),
        runtime_with("all", "0.0.0.0", 25570, LifecycleState::Online),
    ]
    .into_iter()
    .collect();

    assert!(is_port_claimed(&processes, ALL_INTERFACES, 25565, "x"));
    assert!(is_port_claimed(&processes, ip("::"), 25565, "x"));
    assert!(is_port_claimed(&processes, ip("10.0.0.3"), 25570, "x"));
    assert!(is_port_claimed(&processes, ip("::"), 25570, "x"));
    assert!(!is_port_claimed(&processes, ip("10.0.0.3"), 25565, "x"));
    assert_eq!(
        resolve_start_port(&processes, ALL_INTERFACES, 25565, "x", false, |_| true),
        Ok(25566)
    );
}

#[test]
fn next_available_port_keeps_a_port_used_on_another_pinned_address() {
    // BUG-040: the search skipped ports the claim check calls free.
    let processes: HashMap<String, ServerRuntime> = [
        runtime_with("a", "10.0.0.2", 25566, LifecycleState::Online),
        runtime_with("b", "10.0.0.2", 65535, LifecycleState::Online),
    ]
    .into_iter()
    .collect();
    for port in [25566, 65535] {
        assert_eq!(
            find_next_available_port(&processes, ip("10.0.0.3"), port, "x", |_| true),
            Some(port)
        );
    }
}

#[test]
fn a_reassigned_port_skips_ports_the_os_will_not_give_out() {
    // BUG-041: only other managed servers were checked, so a port held by an
    // unmanaged process was handed out and the JVM failed to bind it.
    let processes: HashMap<String, ServerRuntime> =
        [runtime_with("a", "0.0.0.0", 25565, LifecycleState::Online)]
            .into_iter()
            .collect();
    assert_eq!(
        resolve_start_port(&processes, ALL_INTERFACES, 25565, "b", false, |port| port
            != 25566),
        Ok(25567)
    );

    let unmanaged = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let held = unmanaged.local_addr().unwrap().port();
    let found = find_next_available_port(&processes, ALL_INTERFACES, held, "b", |port| {
        can_bind_port(ALL_INTERFACES, port)
    });
    assert_ne!(found, Some(held));
}

#[test]
fn only_a_reassignment_asks_the_os_for_the_port() {
    // The configured port is kept without a check, as before.
    assert_eq!(
        resolve_start_port(&HashMap::new(), ALL_INTERFACES, 25565, "b", false, |_| {
            false
        }),
        Ok(25565)
    );
}

#[test]
fn a_waking_server_can_be_moved_to_the_port_its_own_listener_holds() {
    // The start stops that listener and waits for the port before it spawns.
    let processes: HashMap<String, ServerRuntime> = [
        runtime_with("a", "0.0.0.0", 25565, LifecycleState::Online),
        runtime_with("b", "0.0.0.0", 25566, LifecycleState::Sleeping),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        resolve_start_port(&processes, ALL_INTERFACES, 25565, "b", false, |port| port
            != 25566),
        Ok(25566)
    );
}

// ---------------------------------------------------------------------------
// Reservations and adoption
// ---------------------------------------------------------------------------

#[test]
fn start_reservation_is_a_starting_or_stopping_entry_with_java_and_no_process() {
    for state in [
        LifecycleState::Offline,
        LifecycleState::Starting,
        LifecycleState::Online,
        LifecycleState::Stopping,
        LifecycleState::Crashed,
        LifecycleState::RunningExternal,
        LifecycleState::Sleeping,
    ] {
        let (_, mut runtime) = runtime_with("a", "h", 1, state);
        assert!(!is_start_reservation(&runtime), "no java: {state:?}");
        assert!(is_adopted(&runtime), "{state:?}");

        runtime.java_executable = Some("java".to_string());
        assert_eq!(
            is_start_reservation(&runtime),
            matches!(state, LifecycleState::Starting | LifecycleState::Stopping),
            "{state:?}"
        );
        assert!(!is_adopted(&runtime));

        runtime.pid = Some(1);
        assert!(!is_start_reservation(&runtime), "with pid: {state:?}");
    }
}

#[test]
fn owned_directories_include_reservations_but_not_sleeping_or_adopted() {
    let mut reservation = runtime_with("a", "h", 1, LifecycleState::Starting);
    reservation.1.java_executable = Some("java".to_string());
    let mut sleeping = runtime_with("b", "h", 2, LifecycleState::Sleeping);
    sleeping.1.java_executable = Some("java".to_string());
    let adopted = runtime_with("c", "h", 3, LifecycleState::RunningExternal);
    let processes: HashMap<String, ServerRuntime> =
        [reservation, sleeping, adopted].into_iter().collect();

    assert_eq!(
        owned_running_server_directories(&processes),
        vec!["C:/servers/a".to_string()]
    );
}

// ---------------------------------------------------------------------------
// Stop helpers
// ---------------------------------------------------------------------------

#[test]
fn stop_commands_are_matched_with_namespace_or_slash() {
    // BUG-020 (fixed): `minecraft:stop` is recognized where the provider runs
    // it (Bukkit family), and a leftover `/stop` everywhere, so the exit reads
    // as requested and does not trigger auto-restart.
    assert!(is_stop_command(
        "minecraft:stop",
        &["stop", "minecraft:stop"],
        false
    ));
    assert!(!is_stop_command("minecraft:stop", &["stop"], false));
    assert!(is_stop_command("/stop", &["stop"], false));
    assert!(is_stop_command("\tStop\n", &["stop"], false));
    assert!(!is_stop_command("", &["stop"], false));
    assert!(!is_stop_command("", &["end"], true));
}

#[test]
fn mark_stopping_flags_active_states_and_leaves_terminal_ones() {
    for state in [
        LifecycleState::Starting,
        LifecycleState::Online,
        LifecycleState::Stopping,
        LifecycleState::RunningExternal,
        LifecycleState::Sleeping,
    ] {
        let (_, mut runtime) = runtime_with("a", "h", 1, state);
        mark_stopping(&mut runtime);
        assert_eq!(runtime.state, LifecycleState::Stopping, "{state:?}");
        assert!(runtime.stop_requested);
        assert!(runtime.stop_requested_at.is_some());
    }
    for state in [LifecycleState::Offline, LifecycleState::Crashed] {
        let (_, mut runtime) = runtime_with("a", "h", 1, state);
        mark_stopping(&mut runtime);
        assert_eq!(runtime.state, state);
        // The request is still recorded.
        assert!(runtime.stop_requested);
    }
}

#[test]
fn mark_stopping_cancels_a_pending_sleep_request() {
    // BUG-008: a Stop, Force Kill or console `stop` during the idle-sleep stop
    // must land Offline, so it drops the sleep request the supervisor's
    // terminal_state reads (which would otherwise pick Sleeping).
    let (_, mut runtime) = runtime_with("a", "h", 1, LifecycleState::Stopping);
    runtime.sleep_requested = true;
    mark_stopping(&mut runtime);
    assert!(!runtime.sleep_requested);
    assert!(runtime.stop_requested);
    assert_eq!(runtime.state, LifecycleState::Stopping);
}

#[test]
fn mark_sleeping_stops_with_the_sleep_request_set() {
    let (_, mut runtime) = runtime_with("a", "h", 1, LifecycleState::Online);
    mark_sleeping(&mut runtime);
    assert!(runtime.sleep_requested);
    assert!(runtime.stop_requested);
    assert!(runtime.stop_requested_at.is_some());
    assert_eq!(runtime.state, LifecycleState::Stopping);
}

#[test]
fn a_repeated_stop_request_keeps_the_first_grace_period() {
    // BUG-052: every further stop moved `stop_requested_at`, so a hung server
    // was not force-killed while the requests kept coming. A stop that cancels
    // a sleep counts too: the shutdown command went out with the sleep.
    for first in [mark_stopping, mark_sleeping] {
        let (_, mut runtime) = runtime_with("a", "h", 1, LifecycleState::Online);
        first(&mut runtime);
        let requested_at = runtime.stop_requested_at;
        std::thread::sleep(Duration::from_millis(20));
        mark_stopping(&mut runtime);
        assert_eq!(runtime.stop_requested_at, requested_at);
    }
}

#[test]
fn release_sleeping_signals_the_listener_and_reports_offline() {
    let (_, mut runtime) = runtime_with("a", "h", 25590, LifecycleState::Sleeping);
    let flag = Arc::new(AtomicBool::new(false));
    runtime.sleep_stop = Some(flag.clone());
    runtime.tunnel_address = Some("x.playit.gg".to_string());
    runtime.upnp_address = Some("1.2.3.4:25590".to_string());
    runtime.upnp_error = Some("old".to_string());

    let event = release_sleeping(&mut runtime);
    assert!(flag.load(Ordering::Relaxed));
    assert!(runtime.sleep_stop.is_none());
    assert!(runtime.tunnel_address.is_none());
    assert!(runtime.upnp_address.is_none());
    assert!(runtime.upnp_error.is_none());
    assert_eq!(event.directory, "C:/servers/a");
    assert_eq!(event.state, LifecycleState::Offline);
    assert_eq!(event.server_port, Some(25590));
    // The runtime's own state is left for the caller to remove.
    assert_eq!(runtime.state, LifecycleState::Sleeping);

    // Without a listener it is a no-op.
    stop_sleep_listener(&mut runtime);
    assert!(runtime.sleep_stop.is_none());
}

// ---------------------------------------------------------------------------
// Snapshots
// ---------------------------------------------------------------------------

#[test]
fn snapshots_copy_the_runtime_or_report_offline() {
    let (_, mut runtime) = runtime_with("a", "h", 25580, LifecycleState::Online);
    runtime.pid = Some(77);
    runtime.exit_code = Some(1);
    runtime.stderr_tail = VecDeque::from(vec!["err".to_string()]);
    let snapshot = snapshot_from(&runtime);
    assert_eq!(snapshot.state, LifecycleState::Online);
    assert_eq!(snapshot.pid, Some(77));
    assert_eq!(snapshot.exit_code, Some(1));
    assert_eq!(snapshot.stderr_tail, vec!["err"]);
    assert_eq!(snapshot.server_port, Some(25580));
    assert!(snapshot.sample.is_none());
    assert_eq!(snapshot.started_at, Some(runtime.started_at.to_rfc3339()));

    let offline = offline_snapshot();
    assert_eq!(offline.state, LifecycleState::Offline);
    assert!(offline.pid.is_none() && offline.started_at.is_none());
    assert!(offline.server_port.is_none() && offline.sample.is_none());
    let json = serde_json::to_value(&offline).unwrap();
    assert_eq!(json["state"], "offline");
    assert!(json["serverPort"].is_null());
}
