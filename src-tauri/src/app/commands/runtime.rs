use super::super::support::playit;
use super::super::support::wait_for_auto_backup;
use super::super::support::{
    ALL_INTERFACES, AutoRamPlan, HeapSettings, OnlinePlayers, ProxyKind, RconClient,
    ServerFootprint, can_bind_port, effective_jvm_options, emit_output_reader, emit_system_line,
    ensure_rcon_enabled, format_ram_label, get_runtime_config, infer_provider_version,
    is_auto_ram_mode, is_rcon_managed, is_restoring, isolate_in_own_process_group,
    kill_child_process_group, kill_process_tree, listen_ips_overlap, next_generation,
    no_window_command, offline_state_event, other_servers_heap_gb, patch_mserve_json,
    pid_listening_on_port, plan_auto_ram, probe_port, query_online_players, read_footprint,
    read_rcon_config, release_child_from_app_lifetime, remove_if_current, resolve_listen_ip,
    resolve_telemetry_target, server_key, set_server_port, spawn_supervisor, state_event,
    stop_request, terminate_runtime, tie_child_to_app_lifetime, total_memory_gb,
    wait_for_port_release, write_stdin_line,
};
use super::super::{
    LifecycleState, RuntimeServerConfig, RuntimeState, ServerRuntime, ServerRuntimeSnapshot,
    ServerRuntimeStateEvent, ServerTunnelInfo, TpsCommandState,
};
use super::{inspect_java_executable, launch_upnp, run_blocking};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{Emitter, State};

/// Modern Forge/NeoForge servers are not launched with `-jar`; their installer
/// generates a JVM `@argfile` under `libraries/` that wires up the module path.
/// Returns the `@`-prefixed argfile token (relative to the server directory,
/// which is the child's working directory) when one exists.
fn resolve_launch_argfile(directory: &Path, config: &RuntimeServerConfig) -> Option<String> {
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

/// JVM options that take their value as the next token (`--add-opens x=y`).
const JVM_OPTIONS_WITH_SEPARATE_VALUE: &[&str] = &[
    "--add-opens",
    "--add-exports",
    "--add-reads",
    "--add-modules",
    "--enable-native-access",
    "--module-path",
    "--upgrade-module-path",
    "--patch-module",
    "--limit-modules",
    "-cp",
    "-classpath",
    "--class-path",
];

/// True for a flag the JVM reads (it must come before `-jar`). Everything else,
/// like `--nogui` or Paper's `-o false`, is an argument for the server itself.
/// Case matters: `-D`/`-X` are Java's, lowercase `-d`/`-x` are not. Java's
/// short `-p` (module path) is left out: Paper uses `-p` for the port.
fn is_jvm_flag(flag: &str) -> bool {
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
fn is_heap_size_flag(flag: &str) -> bool {
    ["-Xmx", "-Xms", "-XX:MaxHeapSize=", "-XX:InitialHeapSize="]
        .iter()
        .any(|prefix| flag.starts_with(prefix))
}

/// The per-server extra flags, sorted for the launch command.
#[derive(Debug, Default, PartialEq)]
struct SplitFlags {
    /// JVM options, placed before `-jar`.
    jvm: Vec<String>,
    /// Server arguments, placed after the jar.
    server: Vec<String>,
    /// Heap sizes left out (see `is_heap_size_flag`).
    ignored_heap: Vec<String>,
}

/// Splits the per-server extra flags into JVM options (before `-jar`) and
/// server arguments (after it), keeping each group's order. A JVM option whose
/// value is the next token takes that token with it. Mirrored by
/// `splitCustomFlags` in `src/lib/server-flags-service.ts`.
fn split_custom_flags(flags: &[String]) -> SplitFlags {
    let mut split = SplitFlags::default();
    let mut tokens = flags.iter();
    while let Some(flag) = tokens.next() {
        if is_heap_size_flag(flag) {
            split.ignored_heap.push(flag.clone());
        } else if is_jvm_flag(flag) {
            split.jvm.push(flag.clone());
            if JVM_OPTIONS_WITH_SEPARATE_VALUE.contains(&flag.as_str())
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

fn split_config_flags(config: &RuntimeServerConfig) -> SplitFlags {
    split_custom_flags(config.custom_flags.as_deref().unwrap_or_default())
}

/// The `system` console line for heap sizes left out of the extra flags.
fn describe_ignored_heap_flags(ignored: &[String]) -> Option<String> {
    (!ignored.is_empty()).then(|| {
        format!(
            "Skipped {} from the extra launch flags: memory is set by the server's Memory setting.",
            ignored.join(" ")
        )
    })
}

/// Flags that pick a garbage collector other than G1. HotSpot refuses to start
/// with two collectors, so auto RAM's G1 flags yield to one of these.
fn selects_non_g1_collector(flag: &str) -> bool {
    [
        "-XX:+UseSerialGC",
        "-XX:+UseParallelGC",
        "-XX:+UseParallelOldGC",
        "-XX:+UseConcMarkSweepGC",
        "-XX:+UseZGC",
        "-XX:+UseShenandoahGC",
        "-XX:+UseEpsilonGC",
    ]
    .contains(&flag)
}

fn resolve_server_start_args(
    directory: &Path,
    config: &RuntimeServerConfig,
    heap: &HeapSettings,
) -> Vec<String> {
    // The child inherits mserve's environment, including Java's option variables.
    start_args_with_env(directory, config, heap, |name| {
        std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
    })
}

fn start_args_with_env(
    directory: &Path,
    config: &RuntimeServerConfig,
    heap: &HeapSettings,
    env: impl Fn(&str) -> Option<String>,
) -> Vec<String> {
    let SplitFlags {
        jvm: mut launch_args,
        server: server_flags,
        ..
    } = split_config_flags(config);

    // Forge/NeoForge installations launch through their generated argfile;
    // everything else is a plain executable jar.
    if let Some(argfile) = resolve_launch_argfile(directory, config) {
        launch_args.push(argfile);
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
        heap.periodic_uncommit = !effective_jvm_options(directory, &launch_args, env)
            .iter()
            .any(|option| selects_non_g1_collector(option));
    }
    let mut args = heap.jvm_args();
    args.extend(launch_args);
    args.extend(server_flags);
    args
}

const NO_JAVA_ERROR: &str =
    "No Java runtime is available for this server. Open the Java guide to install Java.";

/// Resolves the Java executable to launch with. The per-server pinned override
/// (persisted in mserve.json) wins; otherwise the caller passes the runtime it
/// resolved on the frontend. There is no implicit bare-`java` fallback — an
/// unspecified runtime is an error so we never silently launch an unsupported
/// system Java.
fn resolve_java_executable(
    config: &RuntimeServerConfig,
    java_executable: Option<&str>,
) -> Result<String, String> {
    if let Some(server_java) = config
        .java_installation
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Ok(server_java.to_string());
    }

    if let Some(resolved) = java_executable
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Ok(resolved.to_string());
    }

    Err(NO_JAVA_ERROR.to_string())
}

fn build_server_start_command(
    directory: &Path,
    config: &RuntimeServerConfig,
    java_executable: &str,
    heap: &HeapSettings,
) -> String {
    let args = resolve_server_start_args(directory, config, heap);
    format!("{} {}", java_executable, args.join(" "))
}

/// The disk/OS reads auto RAM needs, done before taking the `processes` lock.
struct AutoRamInputs {
    footprint: ServerFootprint,
    total_gb: f64,
    java_major: Option<u32>,
}

/// `None` for manual servers (and when total memory can't be read: then the
/// stored manual heap is used rather than a guess).
fn read_auto_ram_inputs(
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
    Some(AutoRamInputs {
        footprint: read_footprint(Some(directory), provider_name, false),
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
fn resolve_heap(
    config: &RuntimeServerConfig,
    auto: Option<&AutoRamInputs>,
    processes: &HashMap<String, ServerRuntime>,
    key: &str,
) -> (HeapSettings, Option<AutoRamPlan>) {
    match auto {
        Some(inputs) => {
            let others = other_servers_heap_gb(processes, key);
            let plan = plan_auto_ram(&inputs.footprint, inputs.total_gb, others);
            (HeapSettings::auto(&plan, inputs.java_major), Some(plan))
        }
        None => (
            HeapSettings::fixed(config.ram.unwrap_or(4.0).max(0.25)),
            None,
        ),
    }
}

/// The `system` console line explaining an auto-RAM start.
fn describe_auto_heap(plan: &AutoRamPlan, heap: &HeapSettings) -> String {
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

/// Confirms the resolved executable actually exists before we try to spawn it,
/// turning a cryptic OS spawn error into an actionable message.
fn ensure_java_executable_exists(java_executable: &str) -> Result<(), String> {
    if PathBuf::from(java_executable).is_file() {
        return Ok(());
    }

    Err(format!(
        "Java executable was not found at \"{java_executable}\". Re-detect Java or pick another runtime in settings."
    ))
}

/// True for proxy software (Velocity/BungeeCord/Waterfall), which has no RCON,
/// no in-game TPS, and only answers a status ping.
fn provider_is_proxy(config: &RuntimeServerConfig) -> bool {
    ProxyKind::from_provider_name(config.provider_name()).is_some()
}

/// Console commands that shut a server down, per provider; the first is the one
/// sent for a graceful stop. BungeeCord/Waterfall only know `end`; Velocity's
/// `shutdown` also answers to `end` and `stop`. Bukkit-family servers also run
/// the namespaced `minecraft:stop`; vanilla and modded servers reject it.
/// Mirrored by `isStopCommand` in `src/pages/server/server-utils.ts`.
fn shutdown_commands_for(config: &RuntimeServerConfig) -> &'static [&'static str] {
    let name = config
        .provider
        .as_ref()
        .map(|provider| provider.name.to_lowercase())
        .unwrap_or_default();
    if name.contains("velocity") {
        &["shutdown", "end", "stop"]
    } else if name.contains("bungee") || name.contains("waterfall") {
        &["end"]
    } else if ["paper", "spigot", "purpur", "folia", "bukkit"]
        .iter()
        .any(|family| name.contains(family))
    {
        &["stop", "minecraft:stop"]
    } else {
        &["stop"]
    }
}

fn resolve_server_id(config: &RuntimeServerConfig, key: &str) -> String {
    config
        .id
        .clone()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| key.to_string())
}

type Processes = Arc<Mutex<HashMap<String, ServerRuntime>>>;

const DEFAULT_MC_PORT: u16 = 25565;

/// Returns the lowest port >= `start_port` that no other managed server claims
/// (see `is_port_claimed`) and that the OS lets us bind, or `None` when every
/// port up to 65535 is taken.
fn find_next_available_port(
    processes: &HashMap<String, ServerRuntime>,
    listen_ip: IpAddr,
    start_port: u16,
    exclude_key: &str,
    can_bind: impl Fn(u16) -> bool,
) -> Option<u16> {
    // A sleeping server's own wake listener lets go of its port before the start
    // spawns, so it doesn't count as taken.
    let own_listener_port = processes
        .get(exclude_key)
        .filter(|own| matches!(own.state, LifecycleState::Sleeping))
        .map(|own| own.server_port);

    (start_port..=u16::MAX).find(|&port| {
        !is_port_claimed(processes, listen_ip, port, exclude_key)
            && (own_listener_port == Some(port) || can_bind(port))
    })
}

/// True when an active managed runtime other than `exclude_key` occupies `port`
/// on an address that overlaps `listen_ip`. Guards both sequential port
/// assignment on start and adoption of external servers (so one answering port
/// can never be attributed to two servers).
fn is_port_claimed(
    processes: &HashMap<String, ServerRuntime>,
    listen_ip: IpAddr,
    port: u16,
    exclude_key: &str,
) -> bool {
    processes.iter().any(|(key, r)| {
        key.as_str() != exclude_key
            && listen_ips_overlap(r.listen_ip, listen_ip)
            && r.server_port == port
            && r.state.is_active()
    })
}

/// The port a start binds: `configured_port`, or the next free one when an
/// active sibling already claims it on `listen_ip`. Proxies are refused instead:
/// they bind from velocity.toml / config.yml, not the server.properties a
/// reassignment writes, so moving them would only point mserve at a port the
/// proxy never uses.
fn resolve_start_port(
    processes: &HashMap<String, ServerRuntime>,
    listen_ip: IpAddr,
    configured_port: u16,
    key: &str,
    is_proxy: bool,
    can_bind: impl Fn(u16) -> bool,
) -> Result<u16, String> {
    if !is_port_claimed(processes, listen_ip, configured_port, key) {
        return Ok(configured_port);
    }
    if is_proxy {
        return Err(format!(
            "Port {configured_port} is already used by another running server. A proxy takes its port from its own config file (velocity.toml or config.yml), so mserve can't move it. Stop the other server, or change the port in that file and in this server's Telemetry port setting."
        ));
    }
    find_next_available_port(processes, listen_ip, DEFAULT_MC_PORT, key, can_bind).ok_or_else(
        || format!("No free port is available for this server (port {configured_port} is in use)."),
    )
}

/// A runtime record for `config` with no process attached: the start path
/// reserves the key with one of these and fills the child in once it spawned;
/// adoption keeps it process-less.
pub(in crate::app) fn new_runtime(
    directory: String,
    key: &str,
    config: &RuntimeServerConfig,
    host: String,
    server_port: u16,
    generation: u64,
    state: LifecycleState,
) -> ServerRuntime {
    ServerRuntime {
        directory,
        child: None,
        stdin: None,
        pid: None,
        started_at: chrono::Utc::now(),
        state,
        exit_code: None,
        stderr_tail: VecDeque::new(),
        rcon: None,
        host,
        listen_ip: ALL_INTERFACES,
        server_port,
        is_proxy: provider_is_proxy(config),
        shutdown_commands: shutdown_commands_for(config),
        server_id: resolve_server_id(config, key),
        configured_ram: config.ram,
        provider_version: infer_provider_version(config),
        tps_state: TpsCommandState::Unknown,
        latest_sample: None,
        generation,
        stop_requested: false,
        stop_requested_at: None,
        playit_stop: None,
        tunnel_address: None,
        java_executable: None,
        auto_restart: false,
        ever_online: false,
        force_killed: false,
        sleep_enabled: false,
        sleep_idle_minutes: 15,
        sleep_motd: default_sleep_motd(),
        sleep_requested: false,
        sleep_stop: None,
        upnp_stop: None,
        upnp_address: None,
        upnp_error: None,
    }
}

/// A start in progress: the key is claimed (see `start_server_internal`) but the
/// JVM isn't attached yet. `Stopping` means a stop/force-kill cancelled it.
fn is_start_reservation(runtime: &ServerRuntime) -> bool {
    runtime.child.is_none()
        && runtime.pid.is_none()
        && runtime.java_executable.is_some()
        && matches!(
            runtime.state,
            LifecycleState::Starting | LifecycleState::Stopping
        )
}

/// A server mserve found running but didn't spawn: owned runtimes (including
/// start reservations and sleeping servers) always record their Java executable.
fn is_adopted(runtime: &ServerRuntime) -> bool {
    runtime.child.is_none() && runtime.java_executable.is_none()
}

const ADOPTED_SERVER_ERROR: &str = "This server was started outside mserve. Stop it there (or use Force Kill) before starting it from mserve.";

/// Whether a start may replace the key's `existing` entry. On success, returns
/// the port a sleeping server's wake listener holds (the start must wait for it).
fn check_start_over_existing(existing: &mut ServerRuntime) -> Result<Option<u16>, String> {
    if is_start_reservation(existing) {
        return Err("Server is already starting.".to_string());
    }
    // A child that has exited is still the supervisor's to reap: only it emits
    // the terminal event, runs the on-close backup and releases the pid from
    // the app's lifetime, and replacing the entry would make it quit without.
    match existing.child.as_mut().map(|child| child.try_wait()) {
        Some(Ok(None)) => return Err("Server is already running.".to_string()),
        Some(Ok(Some(_))) => {
            return Err("Server is still shutting down. Try again in a moment.".to_string());
        }
        _ => {}
    }
    if is_adopted(existing) {
        return Err(ADOPTED_SERVER_ERROR.to_string());
    }
    if matches!(existing.state, LifecycleState::Sleeping) {
        return Ok(Some(existing.server_port));
    }
    Ok(None)
}

/// How long a start waits for a supervisor to reap its exiting child. The
/// supervisor polls every 5s while online, plus its probe time.
const REAP_WAIT: Duration = Duration::from_secs(8);

/// Waits (lock released between polls) while the key's child has exited, or
/// was force killed, but its supervisor hasn't reaped it yet. Force Kill marks
/// the server offline in the UI as soon as the kill is sent, so a Start right
/// after it lands here instead of failing with "still shutting down".
fn wait_for_supervisor_reap(processes: &Processes, key: &str, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        let reaping = processes.lock().is_ok_and(|mut guard| {
            guard.get_mut(key).is_some_and(|runtime| {
                let force_killed = runtime.force_killed;
                runtime
                    .child
                    .as_mut()
                    .is_some_and(|child| force_killed || matches!(child.try_wait(), Ok(Some(_))))
            })
        });
        if !reaping || Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Directories of the servers whose process mserve owns (or is spawning), i.e.
/// the ones a real quit kills. Sleeping servers have no process (just a wake
/// listener) and adopted servers aren't mserve's to kill, so neither counts
/// toward the close warning.
pub(in crate::app) fn owned_running_server_directories(
    processes: &HashMap<String, ServerRuntime>,
) -> Vec<String> {
    processes
        .values()
        .filter(|r| r.child.is_some() || is_start_reservation(r))
        .map(|r| r.directory.clone())
        .collect()
}

/// Brings up this server's playit tunnel asynchronously (when enabled) so server
/// start isn't blocked on network I/O. Provisions/reuses the tunnel, starts the
/// in-process agent, stores its stop handle on the runtime, and emits
/// `playit-tunnel-state` transitions. If the server is torn down while the tunnel
/// is still coming up, the freshly-started agent is stopped immediately.
fn launch_tunnel(
    app: tauri::AppHandle,
    processes: Processes,
    key: String,
    directory: String,
    config: &RuntimeServerConfig,
    server_port: u16,
    generation: u64,
) {
    if !config.tunnel_enabled {
        return;
    }
    let directory_path = PathBuf::from(directory.trim());
    let Some(secret) = playit::read_secret(&app) else {
        playit::emit_tunnel_state(
            &app,
            &directory,
            "error",
            None,
            Some("playit.gg account is not connected.".to_string()),
        );
        return;
    };

    let server_name = directory_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("mserve-server")
        .to_string();
    let stored_id = config.tunnel_id.clone();

    playit::emit_tunnel_state(&app, &directory, "starting", None, None);

    tauri::async_runtime::spawn(async move {
        let progress = {
            let app = app.clone();
            let directory = directory.clone();
            let directory_path = directory_path.clone();
            move |update: playit::TunnelProgress| match update {
                // Save the id the moment the tunnel exists, so a start that times
                // out while playit is still allocating reuses it next time.
                playit::TunnelProgress::Created(id) => {
                    let _ =
                        patch_mserve_json(&directory_path, &[("tunnel_id", serde_json::json!(id))]);
                }
                playit::TunnelProgress::Pending(status) => {
                    playit::emit_tunnel_progress(
                        &app,
                        &directory,
                        "starting",
                        None,
                        None,
                        Some(status),
                    );
                }
            }
        };
        match playit::start_tunnel(secret, server_name, server_port, stored_id, progress).await {
            Ok(handle) => {
                // Attach the stop handle to the runtime — but only if this server is
                // still the same live generation. If it went down (or restarted)
                // during setup, stop the agent we just started.
                let attached = match processes.lock() {
                    Ok(mut guard) => match guard.get_mut(&key) {
                        Some(rt)
                            if rt.generation == generation
                                && rt.child.is_some()
                                && !rt.stop_requested =>
                        {
                            rt.playit_stop = Some(handle.cancel.clone());
                            rt.tunnel_address = Some(handle.address.clone());
                            true
                        }
                        _ => false,
                    },
                    Err(_) => false,
                };

                if !attached {
                    playit::stop_agent(&handle.cancel);
                    playit::emit_tunnel_state(&app, &directory, "offline", None, None);
                    return;
                }

                // Persist the tunnel id + public address so a later start reuses
                // the same tunnel instead of allocating a new one.
                let _ = patch_mserve_json(
                    &directory_path,
                    &[
                        ("tunnel_id", serde_json::json!(handle.tunnel_id)),
                        ("tunnel_address", serde_json::json!(handle.address)),
                    ],
                );
                playit::emit_tunnel_state(&app, &directory, "online", Some(handle.address), None);
            }
            Err(err) => {
                playit::emit_tunnel_state(&app, &directory, "error", None, Some(err));
            }
        }
    });
}

/// The default sleeping-server MOTD, shown in the client server list while a
/// server naps. Shares the canonical string with the config layer.
pub(in crate::app) fn default_sleep_motd() -> String {
    super::super::support::DEFAULT_SLEEP_MOTD.to_string()
}

/// Drops a failed start's reservation (only while it is still ours) and reports
/// the server offline — unless a newer runtime has taken the key since.
fn release_reservation(
    processes: &Processes,
    key: &str,
    generation: u64,
    directory: &str,
    server_port: u16,
    app: &tauri::AppHandle,
) {
    let removed = remove_if_current(processes, key, generation).is_some();
    let replaced = processes.lock().is_ok_and(|guard| guard.contains_key(key));
    if removed || !replaced {
        let _ = app.emit(
            "server-runtime-state",
            offline_state_event(directory.to_string(), server_port),
        );
    }
}

/// Core start routine, shared by the `start_server` command, the restart flow,
/// backend auto-restart (supervisor), and sleep-mode wake (sleep listener).
pub(in crate::app) fn start_server_internal(
    directory: String,
    java_executable: Option<String>,
    processes: Processes,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let directory_path = PathBuf::from(directory.trim());
    if !directory_path.exists() || !directory_path.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }

    let config = get_runtime_config(&directory_path)?;
    let key = server_key(&directory);
    wait_for_auto_backup(&app, &directory)?;
    let java_executable = resolve_java_executable(&config, java_executable.as_deref())?;
    ensure_java_executable_exists(&java_executable)?;
    let (host, configured_port) = resolve_telemetry_target(&config, &directory_path);
    let is_proxy = provider_is_proxy(&config);
    let listen_ip = resolve_listen_ip(&directory_path, config.provider_name(), &host);
    let auto_ram = read_auto_ram_inputs(&directory_path, &config, &java_executable);
    let generation = next_generation();
    wait_for_supervisor_reap(&processes, &key, REAP_WAIT);

    // Claim the key in the same critical section as the "already running" check,
    // so concurrent starters (this command, a restart thread, auto-restart, a
    // wake) can never both spawn a JVM for one server. A sleeping entry means the
    // wake listener owns the port — signal it to stop; the port-free wait below
    // is the "wake" path.
    let (sleeping_port, server_port, heap, auto_plan) = {
        let mut guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
        if is_restoring(&key) {
            return Err(
                "A backup is being restored for this server. Try again when it's done.".to_string(),
            );
        }
        let sleeping_port = match guard.get_mut(&key) {
            Some(existing) => check_start_over_existing(existing)?,
            None => None,
        };

        // Sequential port assignment: if the resolved port is already claimed by
        // another active managed server, step up to the next free port (proxies
        // are refused instead, see `resolve_start_port`). Decided
        // under the same lock that publishes the reservation (which carries the
        // port), so two siblings starting together can't both pick the same one.
        // Runs before the old entry is torn down, so a "no free port" error leaves
        // a sleeping server's wake listener and public access intact.
        let server_port =
            resolve_start_port(&guard, listen_ip, configured_port, &key, is_proxy, |port| {
                can_bind_port(listen_ip, port)
            })?;

        if let Some(existing) = guard.get_mut(&key) {
            stop_sleep_listener(existing);
            existing.stop_public_access();
        }

        let mut reservation = new_runtime(
            directory.clone(),
            &key,
            &config,
            host.clone(),
            server_port,
            generation,
            LifecycleState::Starting,
        );
        let (heap, auto_plan) = resolve_heap(&config, auto_ram.as_ref(), &guard, &key);
        // The heap this run may grow to: other auto servers plan around it, and
        // telemetry reports RAM as a percent of it.
        reservation.configured_ram = Some(heap.max_gb);
        reservation.listen_ip = listen_ip;
        reservation.java_executable = Some(java_executable.clone());
        reservation.auto_restart = config.auto_restart;
        reservation.sleep_enabled = config.sleep_enabled && !is_proxy;
        reservation.sleep_idle_minutes = config.sleep_idle_minutes.unwrap_or(15).max(1);
        reservation.sleep_motd = config
            .sleep_motd
            .clone()
            .filter(|motd| !motd.trim().is_empty())
            .unwrap_or_else(default_sleep_motd);
        guard.insert(key.clone(), reservation);
        (sleeping_port, server_port, heap, auto_plan)
    };

    let spawn = || -> Result<u16, String> {
        if let Some(port) = sleeping_port {
            wait_for_port_release(&directory_path, port);
        }

        let args = resolve_server_start_args(&directory_path, &config, &heap);
        let command_str =
            build_server_start_command(&directory_path, &config, &java_executable, &heap);
        eprintln!("[Server] Executing: {command_str}");
        if let Some(plan) = &auto_plan {
            emit_system_line(&app, &directory, describe_auto_heap(plan, &heap));
        }
        if let Some(line) = describe_ignored_heap_flags(&split_config_flags(&config).ignored_heap) {
            emit_system_line(&app, &directory, line);
        }

        // Persist a reassigned port so future starts and the frontend stay in sync.
        // Never for proxies: they don't read server.properties (BUG-014).
        if server_port != configured_port && !is_proxy {
            // Port `configured_port` is taken by a sibling, so launching without
            // the new port in server.properties would only collide with it.
            set_server_port(&directory_path, server_port).map_err(|e| {
                format!("Could not move the server to free port {server_port}: {e}")
            })?;
            patch_mserve_json(
                &directory_path,
                &[("telemetry_port", serde_json::json!(server_port))],
            )
            .unwrap_or_else(|e| eprintln!("[Server] Could not patch mserve.json port: {e}"));
        }

        // Provision a reliable RCON channel for non-proxy servers, unless the
        // user turned RCON off for this one.
        let rcon = if is_proxy {
            None
        } else if !config.rcon_enabled() {
            emit_system_line(
                &app,
                &directory,
                "RCON is off for this server (Settings > RCON), so TPS and the players panel are unavailable.",
            );
            None
        } else {
            ensure_rcon_enabled(&directory_path)
                .map_err(|err| {
                    emit_system_line(
                        &app,
                        &directory,
                        format!(
                            "RCON was not set up, so live stats and console commands may not work. {err}"
                        ),
                    );
                })
                .ok()
        };

        let mut command = no_window_command(&java_executable);
        command
            .args(args)
            .current_dir(&directory_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        isolate_in_own_process_group(&mut command);
        let mut child = command
            .spawn()
            .map_err(|err| format!("Failed to start java process: {err}"))?;

        // Bind the server (and everything it spawns) to mserve's lifetime so an
        // mserve crash or "End task" can never leave an orphaned java process
        // squatting on the port.
        tie_child_to_app_lifetime(&child);

        let stdin = child.stdin.take().map(|stdin| Arc::new(Mutex::new(stdin)));
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let pid = child.id();
        let started_at = chrono::Utc::now();

        // Attach the child to our reservation — unless a stop, force-kill or
        // delete cancelled the start while we were spawning.
        let mut cancelled = Some(child);
        if let Ok(mut guard) = processes.lock()
            && let Some(runtime) = guard.get_mut(&key)
            && runtime.generation == generation
            && !runtime.stop_requested
        {
            runtime.child = cancelled.take();
            runtime.stdin = stdin;
            runtime.pid = Some(pid);
            runtime.started_at = started_at;
            runtime.rcon = rcon;
            runtime.server_port = server_port;
        }
        if let Some(mut child) = cancelled {
            kill_child_process_group(&child);
            let _ = child.kill();
            let _ = child.wait();
            release_child_from_app_lifetime(pid);
            return Err("The start was cancelled.".to_string());
        }

        if let Some(stdout) = stdout {
            emit_output_reader(
                stdout,
                directory.clone(),
                key.clone(),
                "stdout",
                app.clone(),
                processes.clone(),
            );
        }
        if let Some(stderr) = stderr {
            emit_output_reader(
                stderr,
                directory.clone(),
                key.clone(),
                "stderr",
                app.clone(),
                processes.clone(),
            );
        }

        // Bring up the playit tunnel (if enabled) off the start path — it
        // provisions over the network and must not block or fail the server start.
        launch_tunnel(
            app.clone(),
            processes.clone(),
            key.clone(),
            directory.clone(),
            &config,
            server_port,
            generation,
        );
        // Likewise ask the router to forward the port (UPnP), when enabled.
        launch_upnp(
            app.clone(),
            processes.clone(),
            key.clone(),
            directory.clone(),
            config.upnp_enabled,
            server_port,
            generation,
        );

        spawn_supervisor(processes.clone(), app.clone(), key.clone(), generation);

        let _ = app.emit(
            "server-runtime-state",
            ServerRuntimeStateEvent {
                directory: directory.clone(),
                state: LifecycleState::Starting,
                pid: Some(pid),
                started_at: Some(started_at.to_rfc3339()),
                exit_code: None,
                stderr_tail: Vec::new(),
                server_port: Some(server_port),
            },
        );
        Ok(server_port)
    };

    match spawn() {
        Ok(_) => Ok("Server started.".to_string()),
        Err(err) => {
            release_reservation(&processes, &key, generation, &directory, server_port, &app);
            Err(err)
        }
    }
}

#[tauri::command]
pub(in crate::app) async fn start_server(
    directory: String,
    java_executable: Option<String>,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let processes = state.processes.clone();
    run_blocking(move || start_server_internal(directory, java_executable, processes, app)).await
}

#[tauri::command]
pub(in crate::app) async fn get_server_start_command(
    directory: String,
    java_executable: Option<String>,
    state: State<'_, RuntimeState>,
) -> Result<String, String> {
    let processes = state.processes.clone();
    run_blocking(move || {
        let directory_path = PathBuf::from(directory.trim());
        if !directory_path.exists() || !directory_path.is_dir() {
            return Err("Server directory does not exist.".to_string());
        }

        let config = get_runtime_config(&directory_path)?;
        let java_executable = resolve_java_executable(&config, java_executable.as_deref())?;
        let auto_ram = read_auto_ram_inputs(&directory_path, &config, &java_executable);
        let (heap, _) = {
            let guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
            resolve_heap(&config, auto_ram.as_ref(), &guard, &server_key(&directory))
        };
        Ok(build_server_start_command(
            &directory_path,
            &config,
            &java_executable,
            &heap,
        ))
    })
    .await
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
        let total_gb =
            total_memory_gb().ok_or_else(|| "Failed to query system memory.".to_string())?;
        let others = {
            let guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
            other_servers_heap_gb(
                &guard,
                &server_key(directory.as_deref().unwrap_or_default()),
            )
        };
        Ok(plan_auto_ram(&footprint, total_gb, others))
    })
    .await
}

/// When a console command is a graceful shutdown for this server (see
/// [`shutdown_commands_for`]), the line to send in its place; `None` for any
/// other command. Matches the frontend's `isStopCommand`, and is used so a
/// console-typed stop is recorded as a requested close (no crash, no
/// auto-restart). Proxies take a trailing reason (`end <message>`); game servers
/// only a bare `stop` (or `minecraft:stop` where the provider runs it).
/// Matching ignores case and works on the [`normalize_console_command`] form;
/// the returned line uses the provider's own spelling plus any proxy reason, so
/// `STOP` reaches a case-sensitive vanilla console as `stop` and the server
/// really stops instead of being force-killed later.
fn canonical_stop_command(
    command: &str,
    shutdown_commands: &[&str],
    is_proxy: bool,
) -> Option<String> {
    let command = normalize_console_command(command);
    let word = if is_proxy {
        command.split_whitespace().next().unwrap_or_default()
    } else {
        command
    };
    let canonical = shutdown_commands
        .iter()
        .find(|candidate| candidate.eq_ignore_ascii_case(word))?;
    Some(format!("{canonical}{}", &command[word.len()..]))
}

/// Test shorthand: whether [`canonical_stop_command`] reads it as a stop.
#[cfg(test)]
fn is_stop_command(command: &str, shutdown_commands: &[&str], is_proxy: bool) -> bool {
    canonical_stop_command(command, shutdown_commands, is_proxy).is_some()
}

/// The console line as written to the server's stdin: surrounding whitespace
/// and any leading slashes removed, so `/ stop` is sent (and classified) as
/// `stop`.
fn normalize_console_command(command: &str) -> &str {
    command.trim().trim_start_matches('/').trim()
}

/// Signals a sleeping server's wake listener to shut down (releasing the port).
/// No-op for a server that isn't sleeping.
fn stop_sleep_listener(runtime: &mut ServerRuntime) {
    if let Some(flag) = runtime.sleep_stop.take() {
        flag.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Tears down a sleeping server's wake listener and the tunnel agent that kept
/// fronting it, returning the offline event to emit once the entry is removed.
pub(in crate::app) fn release_sleeping(runtime: &mut ServerRuntime) -> ServerRuntimeStateEvent {
    stop_sleep_listener(runtime);
    runtime.stop_public_access();
    offline_state_event(runtime.directory.clone(), runtime.server_port)
}

/// Emits an offline lifecycle event plus the matching tunnel-offline event.
pub(in crate::app) fn emit_offline(app: &tauri::AppHandle, event: ServerRuntimeStateEvent) {
    let directory = event.directory.clone();
    let _ = app.emit("server-runtime-state", event);
    playit::emit_tunnel_state(app, &directory, "offline", None, None);
}

/// Flags a runtime as gracefully stopping (idempotent). Already-terminal
/// (offline/crashed) runtimes are left as-is so their state isn't resurrected.
/// A stop overrides a pending sleep request, so the exit lands Offline instead
/// of parking in Sleeping (use `mark_sleeping` to stop into sleep). Repeated
/// requests keep the first one's grace period.
fn mark_stopping(runtime: &mut ServerRuntime) {
    runtime.sleep_requested = false;
    runtime.stop_requested = true;
    runtime.stop_requested_at.get_or_insert_with(Instant::now);
    if !matches!(
        runtime.state,
        LifecycleState::Offline | LifecycleState::Crashed
    ) {
        runtime.state = LifecycleState::Stopping;
    }
}

/// Flags a runtime as gracefully stopping into sleep mode: the supervisor reads
/// `sleep_requested` on exit and parks the server in `Sleeping`.
fn mark_sleeping(runtime: &mut ServerRuntime) {
    mark_stopping(runtime);
    runtime.sleep_requested = true;
}

/// After an out-of-lock RCON shutdown, marks the runtime stopping — if it is still
/// the same runtime — and reports it.
fn mark_stopping_if_current(
    processes: &Processes,
    key: &str,
    generation: u64,
    app: &tauri::AppHandle,
) {
    let event = processes.lock().ok().and_then(|mut guard| {
        let runtime = guard.get_mut(key)?;
        if runtime.generation != generation {
            return None;
        }
        mark_stopping(runtime);
        Some(state_event(runtime))
    });
    if let Some(event) = event {
        let _ = app.emit("server-runtime-state", event);
    }
}

fn stop_server_blocking(
    directory: &str,
    processes: &Processes,
    app: &tauri::AppHandle,
) -> Result<String, String> {
    let key = server_key(directory);
    let mut guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
    let runtime = guard
        .get_mut(&key)
        .ok_or_else(|| "Server is not running.".to_string())?;

    // A sleeping server has no process — just tear the wake listener down and
    // report it offline (this is "stop sleeping").
    if matches!(runtime.state, LifecycleState::Sleeping) {
        let event = release_sleeping(runtime);
        guard.remove(&key);
        drop(guard);
        emit_offline(app, event);
        return Ok("Server is no longer sleeping.".to_string());
    }

    // Still spawning: flag the reservation; the start path kills the fresh JVM
    // instead of attaching it.
    if is_start_reservation(runtime) {
        mark_stopping(runtime);
        let event = state_event(runtime);
        drop(guard);
        let _ = app.emit("server-runtime-state", event);
        return Ok("Cancelling the start.".to_string());
    }

    // Prefer stdin for owned servers (output shows in the terminal); fall back to
    // RCON for adopted servers. The supervisor detects exit and emits `offline`.
    if let Some(stop) = stop_request(runtime) {
        mark_stopping(runtime);
        let event = state_event(runtime);
        drop(guard);
        let _ = app.emit("server-runtime-state", event);
        stop.send();
        return Ok("Stopping server.".to_string());
    }

    let Some(rcon) = runtime.rcon.clone() else {
        return Err(
            "mserve didn't start this server and can't reach it over RCON (RCON may be off in its settings). Use Force Kill."
                .to_string(),
        );
    };
    let host = runtime.host.clone();
    let generation = runtime.generation;
    let command = runtime.shutdown_commands.first().copied().unwrap_or("stop");
    drop(guard);
    let mut client =
        RconClient::connect(&host, rcon.port, &rcon.password, Duration::from_millis(900))
            .map_err(|err| format!("Could not reach the server over RCON to stop it ({err})."))?;
    // Connected: the shutdown is going out. A server that stops quickly can drop
    // the socket before replying, so a missing reply doesn't mean it ignored us.
    mark_stopping_if_current(processes, &key, generation, app);
    if let Err(err) = client.command(command) {
        return Err(format!(
            "Sent the stop over RCON but got no reply ({err}); the server may still be shutting down."
        ));
    }

    Ok("Stopping server.".to_string())
}

#[tauri::command]
pub(in crate::app) async fn stop_server(
    directory: String,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let processes = state.processes.clone();
    run_blocking(move || stop_server_blocking(&directory, &processes, &app)).await
}

/// Manually parks an owned, non-proxy, online server in sleep mode right now —
/// the same graceful-stop-into-`Sleeping` path the idle timer takes, except it
/// bypasses the `sleep_enabled` config gate entirely: a manual request always
/// wins. The supervisor classifies the exit via `sleep_requested` and spawns the
/// wake listener exactly as it does for an idle-triggered sleep.
#[tauri::command]
pub(in crate::app) async fn sleep_server(
    directory: String,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let processes = state.processes.clone();
    run_blocking(move || sleep_server_blocking(&directory, &processes, &app)).await
}

fn sleep_server_blocking(
    directory: &str,
    processes: &Processes,
    app: &tauri::AppHandle,
) -> Result<String, String> {
    let key = server_key(directory);
    let mut guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
    let runtime = guard
        .get_mut(&key)
        .ok_or_else(|| "Server is not running.".to_string())?;

    if !matches!(runtime.state, LifecycleState::Online) {
        return Err("Server must be online to sleep.".to_string());
    }
    if runtime.is_proxy {
        return Err("Proxy servers don't support sleep mode.".to_string());
    }
    if runtime.child.is_none() {
        return Err(
            "This server was started outside mserve and can't be put to sleep. Use Stop or Force Kill instead."
                .to_string(),
        );
    }

    mark_sleeping(runtime);
    let event = state_event(runtime);
    let stop = stop_request(runtime);
    drop(guard);
    let _ = app.emit("server-runtime-state", event);
    if let Some(stop) = stop {
        stop.send();
    }

    Ok("Putting server to sleep.".to_string())
}

#[tauri::command]
pub(in crate::app) async fn restart_server(
    directory: String,
    java_executable: Option<String>,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let processes = state.processes.clone();
    run_blocking(move || restart_server_blocking(directory, java_executable, processes, app)).await
}

fn restart_server_blocking(
    directory: String,
    java_executable: Option<String>,
    processes: Processes,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let key = server_key(&directory);

    // Signal a graceful stop on the running process (if any).
    let stopping = {
        let mut guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
        match guard.get_mut(&key) {
            Some(runtime) if is_adopted(runtime) => {
                return Err(ADOPTED_SERVER_ERROR.to_string());
            }
            Some(runtime) if runtime.child.is_some() => {
                mark_stopping(runtime);
                Some((state_event(runtime), stop_request(runtime)))
            }
            _ => None,
        }
    };
    if let Some((event, stop)) = stopping {
        let _ = app.emit("server-runtime-state", event);
        if let Some(stop) = stop {
            stop.send();
        }
    }

    // Wait for the old process to exit (supervisor escalates to a kill at grace),
    // then start fresh, off the command thread.
    std::thread::spawn(move || {
        for _ in 0..200 {
            let done = match processes.lock() {
                Ok(guard) => guard.get(&key).is_none_or(|rt| rt.child.is_none()),
                Err(_) => true,
            };
            if done {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        if let Err(err) =
            start_server_internal(directory.clone(), java_executable, processes, app.clone())
        {
            emit_system_line(&app, &directory, format!("Restart failed: {err}"));
        }
    });

    Ok("Restarting server.".to_string())
}

/// Kills the process mserve owns and returns the message to show; `None` when
/// there is no owned process. One that already exited had its chance to save, so
/// it isn't marked force-killed and the supervisor finishes it as usual.
fn force_kill_child(runtime: &mut ServerRuntime) -> Option<&'static str> {
    let child = runtime.child.as_mut()?;
    if matches!(child.try_wait(), Ok(Some(_))) {
        return Some("Server process had already exited.");
    }
    runtime.force_killed = true;
    kill_child_process_group(child);
    let _ = child.kill();
    Some("Server process was force killed.")
}

fn force_kill_server_blocking(
    directory: &str,
    processes: &Processes,
    app: &tauri::AppHandle,
) -> Result<String, String> {
    let key = server_key(directory);

    // Owned child: kill it directly; the supervisor reports the exit.
    let (directory, server_port, generation) = {
        let mut guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
        let Some(runtime) = guard.get_mut(&key) else {
            return Ok("No running server process found.".to_string());
        };
        // Sleeping: mserve itself holds the port with the wake listener. Never
        // fall through to the port-kill path (it would target mserve's own PID).
        if matches!(runtime.state, LifecycleState::Sleeping) {
            let event = release_sleeping(runtime);
            guard.remove(&key);
            drop(guard);
            emit_offline(app, event);
            return Ok("Server is no longer sleeping.".to_string());
        }
        mark_stopping(runtime);
        let event = state_event(runtime);
        // Still spawning: the start path kills the JVM when it sees the flag.
        // (Never port-kill here: during a wake the port may still be mserve's.)
        if is_start_reservation(runtime) {
            drop(guard);
            let _ = app.emit("server-runtime-state", event);
            return Ok("Start cancelled.".to_string());
        }
        if let Some(message) = force_kill_child(runtime) {
            drop(guard);
            let _ = app.emit("server-runtime-state", event);
            return Ok(message.to_string());
        }
        (
            runtime.directory.clone(),
            runtime.server_port,
            runtime.generation,
        )
    };

    // Adopted (externally started) server: we hold no process handle, so kill
    // whatever is actually listening on its port. If nothing is, the process is
    // already gone. Either way the runtime record is stale — drop it and tell
    // the UI the server is offline (the supervisor exits once the entry is gone).
    let result = match pid_listening_on_port(server_port) {
        Some(pid) => kill_process_tree(pid)
            .map(|()| format!("Force killed external server process (PID {pid})."))
            .map_err(|err| format!("Could not kill external server process (PID {pid}): {err}")),
        None => Ok("Server process no longer exists. Cleared its runtime state.".to_string()),
    };

    // Only clear the record we acted on; a start may have replaced it meanwhile.
    if remove_if_current(processes, &key, generation).is_some() {
        emit_offline(app, offline_state_event(directory, server_port));
    }

    result
}

#[tauri::command]
pub(in crate::app) async fn force_kill_server(
    directory: String,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let processes = state.processes.clone();
    run_blocking(move || force_kill_server_blocking(&directory, &processes, &app)).await
}

/// Send the app to the background: destroy the main webview window so the
/// WebView2 renderer is fully torn down (freeing its RAM/CPU) while the Rust
/// process — and therefore every supervisor thread and child server process —
/// keeps running. The window is rebuilt on demand from the tray icon.
#[tauri::command]
pub(in crate::app) fn run_in_background(app: tauri::AppHandle) -> Result<(), String> {
    use tauri::Manager;
    if let Some(window) = app.get_webview_window("main") {
        window.destroy().map_err(|err| err.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub(in crate::app) fn force_kill_all_servers(state: State<'_, RuntimeState>) -> Result<(), String> {
    let mut guard = state.processes.lock().map_err(|_| "Runtime lock failed.")?;
    for runtime in guard.values_mut() {
        mark_stopping(runtime);
        // Release any wake listener so its port is freed on shutdown.
        stop_sleep_listener(runtime);
        runtime.stop_public_access();
        if let Some(child) = runtime.child.as_mut() {
            kill_child_process_group(child);
            let _ = child.kill();
        }
    }
    Ok(())
}

fn send_server_command_blocking(
    directory: &str,
    command: &str,
    processes: &Processes,
    app: &tauri::AppHandle,
) -> Result<(), String> {
    if command.trim().is_empty() {
        return Ok(());
    }
    let normalized = normalize_console_command(command).to_string();

    let key = server_key(directory);
    let mut guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
    let runtime = guard
        .get_mut(&key)
        .ok_or_else(|| "Server is not running.".to_string())?;

    // A console shutdown command is a requested shutdown: mark it so the
    // supervisor treats the ensuing exit as intentional (no `crashed`, no
    // auto-restart). It is sent in the provider's spelling (`STOP` as `stop`).
    let stop_line =
        canonical_stop_command(&normalized, runtime.shutdown_commands, runtime.is_proxy);
    let is_stop = stop_line.is_some();
    let line = stop_line.unwrap_or(normalized);

    if let Some(stdin) = runtime.stdin.clone() {
        let event = is_stop.then(|| {
            mark_stopping(runtime);
            state_event(runtime)
        });
        drop(guard);
        if let Some(event) = event {
            let _ = app.emit("server-runtime-state", event);
        }
        return write_stdin_line(&stdin, &line);
    }

    let Some(rcon) = runtime.rcon.clone() else {
        return Err(
            "mserve didn't start this server and can't reach it over RCON (RCON may be off in its settings), so it can't send commands to it."
                .to_string(),
        );
    };
    let host = runtime.host.clone();
    let generation = runtime.generation;
    drop(guard);
    let mut client =
        RconClient::connect(&host, rcon.port, &rcon.password, Duration::from_millis(900))?;
    // Mark before sending: a shutdown command can close the socket before it
    // replies (see `stop_server_blocking`).
    if is_stop {
        mark_stopping_if_current(processes, &key, generation, app);
    }
    client.command(&line)?;
    Ok(())
}

#[tauri::command]
pub(in crate::app) async fn send_server_command(
    directory: String,
    command: String,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let processes = state.processes.clone();
    run_blocking(move || send_server_command_blocking(&directory, &command, &processes, &app)).await
}

/// The console command that makes a running server re-read whitelist.json.
const WHITELIST_RELOAD_COMMAND: &str = "whitelist reload";

/// Makes a running game server re-read whitelist.json after mserve saved it. A
/// running server keeps the whitelist in memory: without the reload the edit
/// does nothing, and the next `/whitelist add` writes the old list back over
/// it. Nothing is sent while no JVM runs (offline, crashed, sleeping, or a
/// start that hasn't spawned yet): the server reads the file when it boots.
pub(in crate::app) fn reload_whitelist_blocking(
    directory: &str,
    processes: &Processes,
) -> Result<(), String> {
    let key = server_key(directory);
    let guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
    let Some(runtime) = guard.get(&key) else {
        return Ok(());
    };
    let is_running = matches!(
        runtime.state,
        LifecycleState::Starting
            | LifecycleState::Online
            | LifecycleState::RunningExternal
            | LifecycleState::Stopping
    );
    if !is_running || runtime.is_proxy || is_start_reservation(runtime) {
        return Ok(());
    }

    if let Some(stdin) = runtime.stdin.clone() {
        drop(guard);
        return write_stdin_line(&stdin, WHITELIST_RELOAD_COMMAND);
    }
    let Some(rcon) = runtime.rcon.clone() else {
        return Err("mserve has no console or RCON connection to this server".to_string());
    };
    let host = runtime.host.clone();
    drop(guard);
    let mut client =
        RconClient::connect(&host, rcon.port, &rcon.password, Duration::from_millis(900))?;
    let reply = client.command(WHITELIST_RELOAD_COMMAND)?;
    // Vanilla answers "Unknown or incomplete command", Bukkit "Unknown command".
    if reply.to_lowercase().contains("unknown") {
        return Err(format!("the server answered: {}", reply.trim()));
    }
    Ok(())
}

fn get_online_players_blocking(
    directory: &str,
    processes: &Processes,
) -> Result<OnlinePlayers, String> {
    let key = server_key(directory);
    let (rcon, host, is_proxy) = {
        let guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
        let runtime = guard
            .get(&key)
            .ok_or_else(|| "Server is not running.".to_string())?;
        (runtime.rcon.clone(), runtime.host.clone(), runtime.is_proxy)
    };
    if is_proxy {
        return Err("Proxies don't have a player list.".to_string());
    }
    let rcon = rcon.ok_or_else(|| {
        if is_rcon_managed(Path::new(directory)) {
            "RCON isn't set up for this server.".to_string()
        } else {
            "It needs RCON, which is off for this server. Turn on \"Let mserve use RCON\" in Settings > RCON.".to_string()
        }
    })?;
    query_online_players(&host, &rcon, Path::new(directory))
}

/// Who is online (names, op and whitelist status) plus the keep inventory rule,
/// read over RCON for the beginner players panel. Proxies are unsupported.
#[tauri::command]
pub(in crate::app) async fn get_online_players(
    directory: String,
    state: State<'_, RuntimeState>,
) -> Result<OnlinePlayers, String> {
    let processes = state.processes.clone();
    run_blocking(move || get_online_players_blocking(&directory, &processes)).await
}

fn snapshot_from(runtime: &ServerRuntime) -> ServerRuntimeSnapshot {
    ServerRuntimeSnapshot {
        state: runtime.state,
        pid: runtime.pid,
        started_at: Some(runtime.started_at.to_rfc3339()),
        exit_code: runtime.exit_code,
        stderr_tail: runtime.stderr_tail.iter().cloned().collect(),
        sample: runtime.latest_sample.clone(),
        server_port: Some(runtime.server_port),
    }
}

fn offline_snapshot() -> ServerRuntimeSnapshot {
    ServerRuntimeSnapshot {
        state: LifecycleState::Offline,
        pid: None,
        started_at: None,
        exit_code: None,
        stderr_tail: Vec::new(),
        sample: None,
        server_port: None,
    }
}

/// Registers and supervises a server we did not start but found already running
/// (port answering). Lets the UI show it as `running-external` instead of offline.
fn register_external(
    directory: String,
    directory_path: &Path,
    config: &RuntimeServerConfig,
    host: String,
    server_port: u16,
    processes: Processes,
    app: tauri::AppHandle,
) {
    let key = server_key(&directory);
    let generation = next_generation();
    let mut runtime = new_runtime(
        directory,
        &key,
        config,
        host,
        server_port,
        generation,
        LifecycleState::RunningExternal,
    );
    runtime.listen_ip = resolve_listen_ip(directory_path, config.provider_name(), &runtime.host);
    // With RCON off for this server, mserve never connects to it, even when the
    // user turned it back on in server.properties for their own tools.
    if !runtime.is_proxy && config.rcon_enabled() {
        runtime.rcon = read_rcon_config(directory_path);
    }

    {
        let Ok(mut guard) = processes.lock() else {
            return;
        };
        if guard.contains_key(&key) {
            return;
        }
        // Don't adopt a host:port already owned by another managed server (see
        // the guard in `get_server_runtime`); this also closes the race between
        // two concurrent adoption probes for sibling servers sharing a port.
        if is_port_claimed(&guard, runtime.listen_ip, runtime.server_port, &key) {
            return;
        }
        guard.insert(key.clone(), runtime);
    }
    spawn_supervisor(processes, app, key, generation);
}

fn get_server_runtime_blocking(
    directory: String,
    processes: &Processes,
    app: tauri::AppHandle,
) -> Result<ServerRuntimeSnapshot, String> {
    let key = server_key(&directory);
    {
        let guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
        if let Some(runtime) = guard.get(&key) {
            return Ok(snapshot_from(runtime));
        }
    }

    // Untracked: probe for an externally-running server and adopt it if found.
    let directory_path = PathBuf::from(directory.trim());
    if !directory_path.is_dir() {
        return Ok(offline_snapshot());
    }
    let config = get_runtime_config(&directory_path).unwrap_or_default();
    let (host, server_port) = resolve_telemetry_target(&config, &directory_path);
    let listen_ip = resolve_listen_ip(&directory_path, config.provider_name(), &host);

    // Guard against false adoption: clean-slate servers all default to port
    // 25565, so a probe of *this* server's port may actually hit a *different*
    // managed server that is running on the same host:port. If another live
    // runtime already owns this address, this server is not the one answering —
    // report it offline rather than adopting another server's identity/stats.
    {
        let guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
        if is_port_claimed(&guard, listen_ip, server_port, &key) {
            return Ok(offline_snapshot());
        }
    }

    if probe_port(&host, server_port, Duration::from_millis(400)) {
        register_external(
            directory,
            &directory_path,
            &config,
            host,
            server_port,
            processes.clone(),
            app,
        );
        return Ok(ServerRuntimeSnapshot {
            state: LifecycleState::RunningExternal,
            pid: None,
            started_at: None,
            exit_code: None,
            stderr_tail: Vec::new(),
            sample: None,
            server_port: Some(server_port),
        });
    }

    Ok(offline_snapshot())
}

#[tauri::command]
pub(in crate::app) async fn get_server_runtime(
    directory: String,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<ServerRuntimeSnapshot, String> {
    let processes = state.processes.clone();
    run_blocking(move || get_server_runtime_blocking(directory, &processes, app)).await
}

/// Enables or disables public tunneling for a server. The flag is persisted to
/// `mserve.json` (taking effect on the next start), and if the server is already
/// running the tunnel is brought up / torn down live.
#[tauri::command]
pub(in crate::app) fn set_server_tunnel(
    directory: String,
    enabled: bool,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let directory_path = PathBuf::from(directory.trim());
    if !directory_path.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }
    if enabled && !playit::is_claimed(&app) {
        return Err("Connect a playit.gg account before enabling tunneling.".to_string());
    }

    patch_mserve_json(
        &directory_path,
        &[("tunnel_enabled", serde_json::json!(enabled))],
    )?;

    let key = server_key(&directory);
    let processes = state.processes.clone();

    // Snapshot the live state under the lock, then act outside it.
    let action = {
        let mut guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
        match guard.get_mut(&key) {
            Some(runtime) => {
                let running = runtime.child.is_some()
                    && !matches!(
                        runtime.state,
                        LifecycleState::Offline | LifecycleState::Crashed
                    );
                if enabled {
                    if running && runtime.playit_stop.is_none() {
                        Some(("start", runtime.server_port, runtime.generation))
                    } else {
                        None
                    }
                } else if let Some(stop) = runtime.playit_stop.take() {
                    playit::stop_agent(&stop);
                    runtime.tunnel_address = None;
                    Some(("stop", 0, 0))
                } else {
                    None
                }
            }
            None => None,
        }
    };

    match action {
        Some(("start", port, generation)) => {
            let config = get_runtime_config(&directory_path).unwrap_or_default();
            launch_tunnel(app, processes, key, directory, &config, port, generation);
        }
        Some(("stop", _, _)) => {
            playit::emit_tunnel_state(&app, &directory, "offline", None, None);
        }
        _ => {}
    }

    Ok(())
}

/// Returns the current tunnel state for a server (for a freshly-mounted UI).
#[tauri::command]
pub(in crate::app) fn get_server_tunnel(
    directory: String,
    state: State<'_, RuntimeState>,
) -> Result<ServerTunnelInfo, String> {
    let directory_path = PathBuf::from(directory.trim());
    let config = get_runtime_config(&directory_path).unwrap_or_default();
    let enabled = config.tunnel_enabled;

    let key = server_key(&directory);
    let guard = state.processes.lock().map_err(|_| "Runtime lock failed.")?;

    let (address, status) = match guard.get(&key) {
        Some(runtime) if runtime.playit_stop.is_some() => {
            (runtime.tunnel_address.clone(), "online".to_string())
        }
        _ => {
            let status = if enabled { "offline" } else { "disabled" };
            (config.tunnel_address.clone(), status.to_string())
        }
    };

    Ok(ServerTunnelInfo {
        enabled,
        address,
        status,
    })
}

fn delete_server_blocking(
    directory: &str,
    processes: &Processes,
    app: &tauri::AppHandle,
) -> Result<String, String> {
    let directory_path = PathBuf::from(directory.trim());
    if !directory_path.exists() {
        return Err("Server directory does not exist.".to_string());
    }

    // Take the runtime out first: the graceful shutdown below can take ~5s and
    // must not run with the `processes` lock held.
    let key = server_key(directory);
    let removed = {
        let mut guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
        // A JVM may be spawning in this directory right now; trashing it
        // underneath the spawn would race the start.
        if guard.get(&key).is_some_and(is_start_reservation) {
            return Err("The server is still starting. Stop it before deleting it.".to_string());
        }
        guard.remove(&key)
    };
    if let Some(mut runtime) = removed {
        let _ = terminate_runtime(&mut runtime);
        emit_offline(
            app,
            offline_state_event(runtime.directory.clone(), runtime.server_port),
        );
    }

    trash::delete(&directory_path).map_err(|err| err.to_string())?;
    Ok("Server moved to recycle bin.".to_string())
}

#[tauri::command]
pub(in crate::app) async fn delete_server(
    directory: String,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let processes = state.processes.clone();
    run_blocking(move || delete_server_blocking(&directory, &processes, &app)).await
}

#[cfg(test)]
mod characterization_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::support::ServerKind;

    const GAME: &[&str] = &["stop"];
    const BUNGEE: &[&str] = &["end"];
    const VELOCITY: &[&str] = &["shutdown", "end", "stop"];
    const BUKKIT: &[&str] = &["stop", "minecraft:stop"];

    #[test]
    fn game_servers_only_stop_on_a_bare_stop() {
        assert!(is_stop_command("stop", GAME, false));
        assert!(is_stop_command("  STOP ", GAME, false));
        assert!(!is_stop_command("stop now", GAME, false));
        assert!(!is_stop_command("end", GAME, false));
    }

    #[test]
    fn bungeecord_stops_on_end_with_optional_reason() {
        // Regression: `end` used to read as an unrequested exit, so the
        // proxy auto-restarted right after the user shut it down.
        assert!(is_stop_command("end", BUNGEE, true));
        assert!(is_stop_command("end Maintenance", BUNGEE, true));
        assert!(!is_stop_command("stop", BUNGEE, true));
    }

    #[test]
    fn velocity_accepts_shutdown_and_its_aliases() {
        assert!(is_stop_command("shutdown", VELOCITY, true));
        assert!(is_stop_command("end", VELOCITY, true));
        assert!(is_stop_command("stop", VELOCITY, true));
        assert!(!is_stop_command("glist", VELOCITY, true));
    }

    #[test]
    fn bukkit_servers_also_stop_on_a_namespaced_stop() {
        // Regression (BUG-020): `minecraft:stop` read as an unrequested exit
        // on Paper, so the server auto-restarted right after the user stopped it.
        assert!(is_stop_command("minecraft:stop", BUKKIT, false));
        assert!(is_stop_command(" Minecraft:STOP ", BUKKIT, false));
        assert!(is_stop_command("//minecraft:stop", BUKKIT, false));
        assert!(is_stop_command("stop", BUKKIT, false));
        assert!(!is_stop_command("minecraft:stop now", BUKKIT, false));
        assert!(!is_stop_command("bukkit:stop", BUKKIT, false));
        assert!(!is_stop_command("minecraft:", BUKKIT, false));
    }

    #[test]
    fn vanilla_and_modded_servers_ignore_a_namespaced_stop() {
        // They reject `minecraft:stop`, so marking it stopping would get the
        // still-running server force-killed after the stop grace.
        assert!(!is_stop_command("minecraft:stop", GAME, false));
        assert!(!is_stop_command("minecraft:end", BUNGEE, true));
    }

    #[test]
    fn stop_matching_ignores_case_slashes_and_padding() {
        assert!(is_stop_command("STOP", GAME, false));
        assert!(is_stop_command("/stop", GAME, false));
        assert!(is_stop_command("/ stop", GAME, false));
        assert!(is_stop_command(" // Stop ", GAME, false));
        assert!(is_stop_command("/ END Maintenance", BUNGEE, true));
    }

    #[test]
    fn stop_commands_are_sent_in_the_providers_spelling() {
        // A case-sensitive vanilla console rejects `STOP`; sending it as typed
        // left the server running until it was force-killed.
        assert_eq!(
            canonical_stop_command("STOP", GAME, false).as_deref(),
            Some("stop")
        );
        assert_eq!(
            canonical_stop_command("/ Stop", GAME, false).as_deref(),
            Some("stop")
        );
        assert_eq!(
            canonical_stop_command("MINECRAFT:Stop", BUKKIT, false).as_deref(),
            Some("minecraft:stop")
        );
        assert_eq!(
            canonical_stop_command("END Back Soon", BUNGEE, true).as_deref(),
            Some("end Back Soon")
        );
        assert_eq!(
            canonical_stop_command("Shutdown", VELOCITY, true).as_deref(),
            Some("shutdown")
        );
        assert_eq!(canonical_stop_command("say STOP", GAME, false), None);
        assert_eq!(canonical_stop_command("minecraft:stop", GAME, false), None);
    }

    #[test]
    fn console_commands_are_sent_without_slashes_or_padding() {
        assert_eq!(normalize_console_command("/ stop"), "stop");
        assert_eq!(normalize_console_command("  //say hi  "), "say hi");
        assert_eq!(normalize_console_command("list"), "list");
        assert_eq!(normalize_console_command("/"), "");
    }

    fn config(ram_mode: Option<&str>) -> RuntimeServerConfig {
        RuntimeServerConfig {
            file: "paper.jar".to_string(),
            ram: Some(4.0),
            ram_mode: ram_mode.map(str::to_string),
            custom_flags: Some(vec!["--nogui".to_string()]),
            ..Default::default()
        }
    }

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
                "-jar",
                "paper.jar",
                "--nogui"
            ]
        );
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

    /// A child that has already exited, with its status collected by `wait`
    /// the way a start's `try_wait` would collect it.
    fn exited_child() -> std::process::Child {
        #[cfg(windows)]
        let mut command = std::process::Command::new("cmd");
        #[cfg(windows)]
        command.args(["/C", "exit 0"]);
        #[cfg(not(windows))]
        let mut command = std::process::Command::new("sh");
        #[cfg(not(windows))]
        command.args(["-c", "exit 0"]);
        let mut child = command.spawn().expect("spawn a short-lived process");
        child.wait().expect("wait for it to exit");
        child
    }

    /// An online, mserve-owned runtime whose JVM has exited unreaped.
    fn runtime_with_exited_child() -> ServerRuntime {
        let mut runtime = new_runtime(
            "C:/servers/a".to_string(),
            "a",
            &config(Some("manual")),
            "127.0.0.1".to_string(),
            25565,
            1,
            LifecycleState::Online,
        );
        runtime.java_executable = Some("java".to_string());
        let child = exited_child();
        runtime.pid = Some(child.id());
        runtime.child = Some(child);
        runtime
    }

    #[test]
    fn start_refuses_an_exited_child_its_supervisor_has_not_reaped() {
        // Regression (BUG-021): the start reaped the dead child and replaced the
        // entry, so the old supervisor quit on the generation mismatch and its
        // terminal handling (event, on-close backup, releasing the pid from the
        // app's lifetime on Linux) never ran.
        let mut runtime = runtime_with_exited_child();

        let error = check_start_over_existing(&mut runtime).unwrap_err();
        assert!(error.contains("still shutting down"), "{error}");
        assert!(
            !error.contains('\u{2014}'),
            "no em dash in UI copy: {error}"
        );
        // Left for its supervisor to finish.
        assert!(runtime.child.is_some());
        assert!(runtime.pid.is_some());
    }

    #[test]
    fn start_waits_for_the_supervisor_to_reap_an_exited_child() {
        // BUG-021: Force Kill shows the server offline before the supervisor
        // reaps it, so a Start right after waits for the reap instead of failing.
        let processes: Processes = Arc::new(Mutex::new(HashMap::from([(
            "a".to_string(),
            runtime_with_exited_child(),
        )])));
        let supervisor = {
            let processes = processes.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                processes.lock().unwrap().remove("a");
            })
        };

        let started = Instant::now();
        wait_for_supervisor_reap(&processes, "a", Duration::from_secs(30));
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(!processes.lock().unwrap().contains_key("a"));
        supervisor.join().unwrap();

        // A reap that never comes gives up after the timeout.
        processes
            .lock()
            .unwrap()
            .insert("a".to_string(), runtime_with_exited_child());
        wait_for_supervisor_reap(&processes, "a", Duration::from_millis(200));
        assert!(processes.lock().unwrap()["a"].child.is_some());
    }

    #[test]
    fn force_kill_leaves_an_already_exited_child_to_its_supervisor() {
        // Regression (BUG-051): an exit the supervisor hadn't polled yet was
        // marked as a force-kill, which skipped the on-close backup.
        let mut runtime = runtime_with_exited_child();
        let message = force_kill_child(&mut runtime).unwrap();
        assert!(!runtime.force_killed);
        assert!(message.contains("already exited"), "{message}");
        // Left for its supervisor to finish.
        assert!(runtime.child.is_some());
        assert!(runtime.pid.is_some());

        // A second Force Kill doesn't undo a real one.
        runtime.force_killed = true;
        force_kill_child(&mut runtime);
        assert!(runtime.force_killed);
    }

    #[test]
    fn force_kill_ends_a_running_child_and_marks_the_runtime() {
        #[cfg(windows)]
        let mut command = std::process::Command::new("ping");
        #[cfg(windows)]
        command.args(["-n", "60", "127.0.0.1"]);
        #[cfg(not(windows))]
        let mut command = std::process::Command::new("sleep");
        #[cfg(not(windows))]
        command.arg("60");
        command.stdout(Stdio::null());
        isolate_in_own_process_group(&mut command);

        let mut runtime = runtime_with_exited_child();
        runtime.child = Some(command.spawn().expect("spawn a long-lived process"));
        force_kill_child(&mut runtime);
        assert!(runtime.force_killed);
        let status = runtime.child.as_mut().unwrap().wait().unwrap();
        assert!(!status.success());

        runtime.child = None;
        assert!(force_kill_child(&mut runtime).is_none());
    }
}
