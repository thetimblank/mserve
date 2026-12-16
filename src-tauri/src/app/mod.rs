mod commands;
mod support;

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{Emitter, Manager};

// Every `#[tauri::command]` (plus the `__cmd__…`/`__tauri_command_name_…` glue
// the macro generates) must be in scope for `generate_handler!` below. A glob
// keeps this from being a 60-line hand-maintained list that has to be edited
// for every new command.
use commands::*;

#[derive(Debug, Serialize, Deserialize, Clone)]
struct MserveProvider {
    name: String,
    file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    download_url: Option<String>,
    provider_version: String,
    minecraft_version: String,
    jdk_versions: Vec<u32>,
    supported_telemetry: Vec<String>,
    stable: bool,
}

#[derive(Debug, Deserialize)]
struct InitServerPayload {
    directory: String,
    create_directory_if_missing: bool,
    /// True when the directory was pre-populated (modpack install): the jar is
    /// already in place and existing content (e.g. an overrides-provided
    /// server.properties) is expected rather than a conflict.
    #[serde(default)]
    adopt_existing_directory: bool,
    file: String,
    ram: f64,
    /// "auto" | "manual". Missing means "auto": new servers size themselves.
    #[serde(default)]
    ram_mode: Option<String>,
    storage_limit: u32,
    auto_restart: bool,
    #[serde(default)]
    sleep_enabled: bool,
    #[serde(default)]
    sleep_idle_minutes: Option<u32>,
    #[serde(default)]
    sleep_motd: Option<String>,
    auto_backup: Vec<String>,
    auto_backup_interval: u32,
    auto_agree_eula: bool,
    java_installation: Option<String>,
    #[serde(default)]
    custom_flags: Option<Vec<String>>,
    provider: Option<MserveProvider>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct InitServerResult {
    ok: bool,
    message: String,
    id: String,
    file: String,
    directory: String,
}

#[derive(Debug, Deserialize)]
struct RepairMserveJsonPayload {
    /// The id the app already knows the server by. A rebuild keeps it so network
    /// membership, routes and update checks still resolve. `None` falls back to
    /// the existing file's id, then a fresh one.
    #[serde(default)]
    id: Option<String>,
    directory: String,
    file: String,
    ram: f64,
    /// `None` keeps the value from the existing mserve.json (if any).
    #[serde(default)]
    ram_mode: Option<String>,
    storage_limit: u32,
    auto_backup: Vec<String>,
    auto_backup_interval: u32,
    auto_restart: bool,
    /// `None` keeps the value from the existing mserve.json (if any).
    #[serde(default)]
    sleep_enabled: Option<bool>,
    #[serde(default)]
    sleep_idle_minutes: Option<u32>,
    #[serde(default)]
    sleep_motd: Option<String>,
    custom_flags: Vec<String>,
    java_installation: Option<String>,
    provider: Option<MserveProvider>,
    telemetry_host: Option<String>,
    telemetry_port: Option<u16>,
}

#[derive(Debug, Serialize, Clone)]
struct SyncedMserveConfig {
    id: String,
    file: String,
    ram: f64,
    /// "auto": mserve picks the heap at each start (see `support/auto_ram.rs`)
    /// and `ram` is only the manual fallback. "manual": `ram` is the fixed heap.
    ram_mode: String,
    storage_limit: u32,
    auto_backup: Vec<String>,
    auto_backup_interval: u32,
    /// Retention policy: "smart" (thin old backups: dailies → weeklies →
    /// monthlies) or "simple" (only the explicit caps below apply).
    backup_policy: String,
    /// Maximum number of backups to keep. 0 = no count cap.
    backup_max_count: u32,
    /// Delete backups older than this many days. 0 = no age cap.
    backup_max_age_days: u32,
    /// What a backup contains: any of "worlds", "plugins", "mods", "configs".
    backup_scope: Vec<String>,
    auto_restart: bool,
    /// Sleep mode: park the server and hold its port with a wake listener after
    /// `sleep_idle_minutes` with no players; a join attempt boots it back up.
    sleep_enabled: bool,
    sleep_idle_minutes: u32,
    /// MOTD shown in the server list while sleeping (legacy-§ color codes).
    sleep_motd: String,
    custom_flags: Vec<String>,
    java_installation: Option<String>,
    provider: MserveProvider,
    telemetry_host: String,
    telemetry_port: u16,
    created_at: String,
    /// Whether public tunneling (playit.gg) is enabled for this server.
    tunnel_enabled: bool,
    /// The provisioned playit tunnel id, once created (for reuse across starts).
    tunnel_id: Option<String>,
    /// Last-known public tunnel address, surfaced even while offline.
    tunnel_address: Option<String>,
    /// Whether mserve asks the router (UPnP) to forward the port while running.
    upnp_enabled: bool,
    /// Whether mserve provisions RCON on start and uses it (TPS, the players
    /// panel, reaching a server it didn't start). Off: mserve never connects and
    /// leaves the RCON keys in server.properties to the user.
    rcon_enabled: bool,
}

#[derive(Debug, Serialize)]
struct SyncMserveJsonResult {
    status: String,
    message: String,
    config: Option<SyncedMserveConfig>,
    updated: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToggleItemPayload {
    directory: String,
    item_type: String,
    file: String,
    activate: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemActionPayload {
    directory: String,
    item_type: String,
    file: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RestoreBackupPayload {
    directory: String,
    backup_directory: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetBackupLockedPayload {
    directory: String,
    backup_directory: String,
    locked: bool,
}

#[derive(Debug, Deserialize)]
struct UpdateServerSettingsPayload {
    directory: String,
    ram: f64,
    /// `None` keeps the value already in mserve.json.
    #[serde(default)]
    ram_mode: Option<String>,
    storage_limit: u32,
    auto_backup: Vec<String>,
    auto_backup_interval: u32,
    auto_restart: bool,
    #[serde(default)]
    sleep_enabled: bool,
    #[serde(default)]
    sleep_idle_minutes: Option<u32>,
    #[serde(default)]
    sleep_motd: Option<String>,
    custom_flags: Vec<String>,
    java_installation: Option<String>,
    provider: MserveProvider,
    telemetry_host: Option<String>,
    telemetry_port: Option<u16>,
    jar_swap_path: Option<String>,
    new_directory: Option<String>,
    // Backup retention/scope settings. Optional so older callers that don't
    // send them keep the values already in mserve.json.
    backup_policy: Option<String>,
    backup_max_count: Option<u32>,
    backup_max_age_days: Option<u32>,
    backup_scope: Option<Vec<String>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateServerSettingsResult {
    directory: String,
    file: String,
    provider: MserveProvider,
    telemetry_host: String,
    telemetry_port: u16,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UploadItemPayload {
    directory: String,
    item_type: String,
    source_path: String,
}

/// What an upload would install: the item names it creates at the target
/// root, and which of them already exist there and would be replaced.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct UploadPreview {
    names: Vec<String>,
    replaces: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportWorldResult {
    path: String,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct RuntimeServerConfig {
    id: Option<String>,
    file: String,
    ram: Option<f64>,
    ram_mode: Option<String>,
    storage_limit: Option<u32>,
    custom_flags: Option<Vec<String>>,
    java_installation: Option<String>,
    provider: Option<MserveProvider>,
    telemetry_host: Option<String>,
    telemetry_port: Option<u16>,
    #[serde(default)]
    tunnel_enabled: bool,
    #[serde(default)]
    tunnel_id: Option<String>,
    #[serde(default)]
    tunnel_address: Option<String>,
    #[serde(default)]
    upnp_enabled: bool,
    backup_policy: Option<String>,
    backup_max_count: Option<u32>,
    backup_max_age_days: Option<u32>,
    backup_scope: Option<Vec<String>>,
    auto_backup: Option<Vec<String>>,
    auto_backup_interval: Option<u32>,
    #[serde(default)]
    auto_restart: bool,
    #[serde(default)]
    sleep_enabled: bool,
    sleep_idle_minutes: Option<u32>,
    sleep_motd: Option<String>,
    /// Read through `rcon_enabled()`: a missing key means on.
    rcon_enabled: Option<bool>,
}

impl RuntimeServerConfig {
    /// Empty when mserve.json has no provider.
    fn provider_name(&self) -> &str {
        self.provider
            .as_ref()
            .map_or("", |provider| provider.name.as_str())
    }

    /// Whether mserve manages RCON for this server (mserve.json `rcon_enabled`,
    /// on unless the user turned it off).
    fn rcon_enabled(&self) -> bool {
        self.rcon_enabled.unwrap_or(true)
    }
}

/// playit.gg global account status, surfaced to the tunnel settings UI.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlayitStatus {
    claimed: bool,
}

/// Per-server UPnP router-forward snapshot for a freshly mounted UI.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ServerUpnpInfo {
    enabled: bool,
    /// "active" | "starting" | "error" | "off" | "disabled"
    status: String,
    /// Public `ip:port` while the forward is active.
    address: Option<String>,
    error: Option<String>,
}

/// Per-server tunnel snapshot for a freshly-mounted UI.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ServerTunnelInfo {
    enabled: bool,
    address: Option<String>,
    /// "online" | "offline" | "disabled"
    status: String,
}

/// The authoritative lifecycle of a server, owned by the backend supervisor and
/// serialized to the frontend (kebab-case, e.g. "running-external").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
enum LifecycleState {
    Offline,
    Starting,
    Online,
    Stopping,
    Crashed,
    RunningExternal,
    /// Process is down but mserve holds the server port with a wake listener:
    /// pings get a "sleeping" MOTD and a join attempt boots the real server.
    Sleeping,
}

impl LifecycleState {
    /// True while the server is (or may be) up — i.e. not `offline`/`crashed`.
    /// Active runtimes claim their host:port and count as "running" in the UI.
    /// `Sleeping` is active: the wake listener owns the port, so the port must
    /// stay claimed against sibling starts and external adoption.
    fn is_active(self) -> bool {
        !matches!(self, LifecycleState::Offline | LifecycleState::Crashed)
    }
}

/// RCON credentials, provisioned into server.properties on start.
#[derive(Debug, Clone)]
struct RconConfig {
    port: u16,
    password: String,
}

/// Which TPS command this server understands, detected once and cached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TpsCommandState {
    Unknown,
    Paper,
    TickQuery,
    Unsupported,
}

/// A single timestamped telemetry reading. Sent live to the UI and appended to
/// the SQLite time-series store behind the Statistics tab.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct TelemetrySample {
    /// Unix epoch milliseconds.
    timestamp: i64,
    online: bool,
    /// True when the process is down but mserve holds the port in sleep mode.
    /// Mutually exclusive with `online`; a plain-offline sample has both false.
    sleeping: bool,
    players_online: Option<u32>,
    players_max: Option<u32>,
    server_version: Option<String>,
    provider_version: Option<String>,
    tps: Option<f64>,
    /// Process memory as a percent of `heap_max_gb`.
    ram_used: Option<f64>,
    /// Resident set size in bytes (for absolute graphs).
    ram_bytes: Option<u64>,
    /// The max heap (`-Xmx`) this run started with, in GB: the live cap auto
    /// RAM picked, or the fixed manual heap. Live only (not stored).
    heap_max_gb: Option<f64>,
    /// Process CPU percent.
    cpu_used: Option<f64>,
    /// RFC3339 process start time.
    uptime: Option<String>,
}

/// A bucket-averaged history point from the telemetry store.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TelemetryHistoryPoint {
    timestamp: i64,
    online: bool,
    /// Bucket read as sleep mode: process down but the port held by the wake
    /// listener. Never true together with `online`.
    sleeping: bool,
    players_online: Option<u32>,
    tps: Option<f64>,
    ram_bytes: Option<u64>,
    ram_used: Option<f64>,
    cpu_used: Option<f64>,
}

/// Everything the backend tracks for one server. `child`/`stdin`/`pid` are
/// `None` for adopted (externally-started) servers we only observe.
struct ServerRuntime {
    directory: String,
    child: Option<Child>,
    /// Shared so a graceful-stop or console write can happen after the
    /// `processes` lock is released (a full pipe must not wedge the map).
    stdin: Option<support::StdinHandle>,
    pid: Option<u32>,
    started_at: chrono::DateTime<chrono::Utc>,
    state: LifecycleState,
    exit_code: Option<i32>,
    stderr_tail: VecDeque<String>,
    rcon: Option<RconConfig>,
    /// Where mserve connects to for telemetry and RCON.
    host: String,
    /// Where the server accepts players; unspecified means every interface.
    listen_ip: std::net::IpAddr,
    server_port: u16,
    is_proxy: bool,
    /// Console commands that shut this server down; the first is the one mserve
    /// sends for a graceful stop (`stop` for game servers, `end`/`shutdown` for
    /// proxies).
    shutdown_commands: &'static [&'static str],
    server_id: String,
    configured_ram: Option<f64>,
    provider_version: Option<String>,
    tps_state: TpsCommandState,
    latest_sample: Option<TelemetrySample>,
    generation: u64,
    stop_requested: bool,
    stop_requested_at: Option<Instant>,
    /// Stop handle for this server's in-process playit agent (when tunneling is
    /// enabled): cancel it to shut the agent down. `None` until the tunnel has
    /// finished coming up (it is provisioned asynchronously after start).
    playit_stop: Option<tokio_util::sync::CancellationToken>,
    /// Public tunnel address once the agent is online (for the runtime snapshot).
    tunnel_address: Option<String>,
    /// The java executable this run was spawned with, so backend-initiated
    /// restarts/wakes don't depend on the frontend re-resolving Java.
    /// `None` for adopted servers.
    java_executable: Option<String>,
    /// Mirrors mserve.json `auto_restart` at spawn time; owned children only.
    auto_restart: bool,
    /// The run reached Online at least once. Gates backend auto-restart so
    /// boot failures (wrong Java, bad config) stay with the frontend retry.
    ever_online: bool,
    /// The user force-killed this run, so its exit skips the on-close backup
    /// (the world wasn't saved).
    force_killed: bool,
    /// Sleep-mode config mirrored from mserve.json at spawn time.
    sleep_enabled: bool,
    sleep_idle_minutes: u32,
    sleep_motd: String,
    /// The supervisor initiated an idle stop: the terminal state becomes
    /// `Sleeping` (wake listener) instead of `Offline`.
    sleep_requested: bool,
    /// Shutdown flag for the wake listener while `state == Sleeping`.
    sleep_stop: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// Stop handle for this run's UPnP router mapping task (when `upnp_enabled`):
    /// cancel it and the task removes the mapping. Set as soon as the task starts.
    upnp_stop: Option<tokio_util::sync::CancellationToken>,
    /// Public `ip:port` once the router accepted the forward.
    upnp_address: Option<String>,
    /// Why this run's forward failed (kept for a freshly mounted settings UI).
    upnp_error: Option<String>,
}

impl ServerRuntime {
    /// Takes down what makes the server publicly reachable: the playit agent and
    /// the UPnP router mapping. Both tasks clean up after themselves on cancel.
    fn stop_public_access(&mut self) {
        if let Some(stop) = self.playit_stop.take() {
            stop.cancel();
        }
        self.tunnel_address = None;
        if let Some(stop) = self.upnp_stop.take() {
            stop.cancel();
        }
        self.upnp_address = None;
        self.upnp_error = None;
    }
}

#[derive(Default, Clone)]
struct RuntimeState {
    processes: Arc<Mutex<HashMap<String, ServerRuntime>>>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ServerOutputEvent {
    directory: String,
    stream: String,
    line: String,
}

/// Emitted whenever a server's lifecycle state changes.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ServerRuntimeStateEvent {
    directory: String,
    state: LifecycleState,
    pid: Option<u32>,
    started_at: Option<String>,
    exit_code: Option<i32>,
    stderr_tail: Vec<String>,
    /// The actual port the server is bound to. Always carried so the frontend
    /// can keep its view of the address current (e.g. when we reassigned a
    /// conflicting port before spawn).
    server_port: Option<u16>,
}

/// Emitted on each telemetry sample for a running server.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ServerTelemetryEvent {
    directory: String,
    sample: TelemetrySample,
}

/// One-shot snapshot returned by `get_server_runtime` so a freshly-mounted UI
/// can render current state without waiting for the next event.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ServerRuntimeSnapshot {
    state: LifecycleState,
    pid: Option<u32>,
    started_at: Option<String>,
    exit_code: Option<i32>,
    stderr_tail: Vec<String>,
    sample: Option<TelemetrySample>,
    /// The actual port the server is bound to (`None` when not tracked).
    server_port: Option<u16>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PathValidationResult {
    exists: bool,
    is_directory: bool,
    is_file: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DownloadServerJarPayload {
    url: String,
    preferred_file_name: Option<String>,
    download_id: Option<String>,
    /// Expected hashes from `resolve_provider_version`; verified when present.
    #[serde(default)]
    sha256: Option<String>,
    #[serde(default)]
    sha1: Option<String>,
    #[serde(default)]
    md5: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadServerJarResult {
    path: String,
    file_name: String,
    size_bytes: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListProviderVersionsPayload {
    tab: String,
    #[serde(default)]
    include_unstable: bool,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ProviderVersionEntry {
    provider: String,
    tab: String,
    version: String,
    minecraft_version: String,
    /// "stable" | "unstable" | "release" | "snapshot"
    stability: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResolveProviderVersionPayload {
    provider: String,
    version: String,
    #[serde(default)]
    stability: Option<String>,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ResolvedProvider {
    name: String,
    file: String,
    download_url: String,
    provider_version: String,
    minecraft_version: String,
    jdk_versions: Vec<u32>,
    stable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    size_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
    /// Mojang publishes only a SHA-1 for vanilla server jars.
    #[serde(skip_serializing_if = "Option::is_none")]
    sha1: Option<String>,
    /// Purpur publishes only an MD5 per build (an integrity check, not a
    /// security guarantee).
    #[serde(skip_serializing_if = "Option::is_none")]
    md5: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct JavaRuntimeInfo {
    executable_path: String,
    major_version: u32,
    version: String,
    source: String,
    /// CPU architecture from the runtime's `release` file (`OS_ARCH`), normalized
    /// to `x64`, `x86`, `aarch64`, `arm` or the raw value. `None` = unknown.
    arch: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct JavaRuntimeDetectionResult {
    runtimes: Vec<JavaRuntimeInfo>,
    errors: Vec<String>,
    scanned_candidates: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScannedPlugin {
    name: Option<String>,
    file: String,
    url: Option<String>,
    size: Option<u64>,
    activated: bool,
    /// Catalog the item was installed from (`"modrinth"`), from the provenance
    /// sidecar. `None` = added by hand.
    source: Option<String>,
    /// When the item landed in the server folder, in ms since the Unix epoch.
    added_at: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScannedWorld {
    name: Option<String>,
    file: String,
    /// Where the world is on disk. Active worlds follow the server's world
    /// container, so the frontend can't build this path itself.
    path: String,
    /// Whether a backup that includes worlds copies this one. Backups only
    /// look for worlds in the server's root folder.
    backed_up: bool,
    size: Option<u64>,
    activated: bool,
    added_at: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScannedDatapack {
    name: Option<String>,
    file: String,
    /// Where the datapack is on disk. The active folder follows `level-name`,
    /// so the frontend can't build this path itself.
    path: String,
    url: Option<String>,
    size: Option<u64>,
    activated: bool,
    source: Option<String>,
    added_at: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ServerScanResult {
    plugins: Vec<ScannedPlugin>,
    mods: Vec<ScannedPlugin>,
    worlds: Vec<ScannedWorld>,
    datapacks: Vec<ScannedDatapack>,
    backups: Vec<ScannedBackup>,
    worlds_size_bytes: u64,
    backups_size_bytes: u64,
}

/// Disk-usage rollup for one server directory, batched for the dashboard.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ServerStorageInfo {
    directory: String,
    total_bytes: u64,
    worlds_bytes: u64,
    backups_bytes: u64,
}

/// Size and free space of the disk (volume) that holds a path.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DiskSpaceInfo {
    total_bytes: u64,
    available_bytes: u64,
    /// Where the disk is mounted, e.g. `C:\` on Windows or `/home` on Linux.
    mount_point: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScannedBackup {
    directory: String,
    created_at: String,
    size: u64,
    /// User-given label for manual backups.
    name: Option<String>,
    /// Why the backup was created: "manual" | "on_start" | "on_close" |
    /// "interval" | "pre_restore" (absent on backups from older versions).
    reason: Option<String>,
    /// Locked backups are never removed by retention or storage limits.
    locked: bool,
    /// The scopes captured in this backup ("worlds", "plugins", "mods", "configs").
    contents: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateBackupResult {
    backup: ScannedBackup,
    deleted_backups_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RestoreBackupResult {
    deleted_backups_count: usize,
    /// False when nothing the restore replaces held any data, so no safety
    /// snapshot was taken.
    snapshot_created: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AppCloseRequestedPayload {
    running_server_directories: Vec<String>,
}

#[tauri::command]
fn confirm_close(_app: tauri::AppHandle) {
    // std::process::exit avoids the "Failed to unregister class Chrome_WidgetWin_0"
    // error that occurs when Tauri's webview cleanup races with window destruction.
    std::process::exit(0);
}

/// Set once the frontend has finished booting and swapped the splash for the
/// main window, so the splash-timeout fallback doesn't re-show/re-focus it.
static STARTUP_COMPLETED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[tauri::command]
fn complete_startup(app: tauri::AppHandle) {
    STARTUP_COMPLETED.store(true, std::sync::atomic::Ordering::Relaxed);
    if let Some(main_window) = app.get_webview_window("main") {
        let _ = main_window.show();
        let _ = main_window.set_focus();
    }

    if let Some(splash_window) = app.get_webview_window("splashscreen") {
        let _ = splash_window.close();
    }
}

/// Directories of every server whose process mserve owns and would kill on a
/// real quit — used to warn the user first.
fn running_server_directories(app: &tauri::AppHandle) -> Vec<String> {
    let state: tauri::State<'_, RuntimeState> = app.state();
    let guard = state
        .processes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    commands::owned_running_server_directories(&guard)
}

/// Emit `app-close-requested` so the frontend can prompt before shutdown. The
/// frontend confirms via `confirm_close` (or force-kills first if servers run).
fn emit_close_requested(app: &tauri::AppHandle) {
    let _ = app.emit(
        "app-close-requested",
        AppCloseRequestedPayload {
            running_server_directories: running_server_directories(app),
        },
    );
}

/// Window-event handler: on a main-window close request, veto the OS close and
/// route through the frontend close flow (warn about running servers).
///
/// Extracted from the builder chain so it compiles as its own symbol rather than
/// being inlined into the (otherwise enormous) `run` closure.
fn on_main_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    if window.label() == "main"
        && let tauri::WindowEvent::CloseRequested { api, .. } = event
    {
        api.prevent_close();
        emit_close_requested(window.app_handle());
    }
}

/// Bring the UI back from background mode. If the main window still exists just
/// show + focus it; otherwise rebuild it (the webview was destroyed by
/// `run_in_background`). Mirrors the `main` window config in `tauri.conf.json`;
/// the window-state plugin restores the last size/position.
fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }

    let _ =
        tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
            .title("MSERVE")
            .decorations(false)
            .inner_size(DEFAULT_WINDOW_SIZE.0, DEFAULT_WINDOW_SIZE.1)
            .min_inner_size(940.0, 640.0)
            .center()
            .build();
}

/// Tray "Quit" handler. If the UI is open, route through the normal close flow so
/// the running-servers warning can intervene. If we're backgrounded (no window to
/// host the dialog), force-kill servers and exit directly.
fn quit_app(app: &tauri::AppHandle) {
    if app.get_webview_window("main").is_some() {
        emit_close_requested(app);
        show_main_window(app);
        return;
    }

    let state: tauri::State<'_, RuntimeState> = app.state();
    let _ = force_kill_all_servers(state);
    // Give the OS a moment to actually terminate the processes before exit.
    std::thread::sleep(std::time::Duration::from_millis(500));
    std::process::exit(0);
}

/// Build the system tray icon shown while the app runs in the background (and
/// always, so the user can summon the window or quit). Left-clicking the icon —
/// or the "Open MSERVE" menu item — restores the UI; "Quit MSERVE" exits.
fn setup_tray(app: &tauri::AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    use tauri::menu::{MenuBuilder, MenuItemBuilder};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let open_item = MenuItemBuilder::with_id("open", "Open MSERVE").build(app)?;
    let quit_item = MenuItemBuilder::with_id("quit", "Quit MSERVE").build(app)?;
    let menu = MenuBuilder::new(app)
        .items(&[&open_item, &quit_item])
        .build()?;

    let mut tray_builder = TrayIconBuilder::with_id("main-tray")
        .tooltip("MSERVE")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main_window(app),
            "quit" => quit_app(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        tray_builder = tray_builder.icon(icon);
    }

    tray_builder.build(app)?;
    Ok(())
}

/// Fallback main-window size (logical px), used when no monitor can be queried.
/// Kept in sync with the `main` window entry in `tauri.conf.json`.
const DEFAULT_WINDOW_SIZE: (f64, f64) = (1440.0, 900.0);
/// Fraction of the monitor's work area the window fills on first launch.
const WINDOW_WORK_AREA_FRACTION: (f64, f64) = (0.78, 0.82);
/// Bounds on the computed size, so a 4K monitor doesn't produce an absurd window
/// and a small laptop still gets a usable one.
const WINDOW_SIZE_BOUNDS: (f64, f64, f64, f64) = (1120.0, 700.0, 1720.0, 1080.0);
/// Breathing room left around the window on small displays.
const WINDOW_WORK_AREA_MARGIN: f64 = 48.0;

/// Size the main window relative to the monitor it opened on and center it.
///
/// Only runs on first launch: once `tauri-plugin-window-state` has written its
/// state file, that plugin owns size/position and we must not clobber the user's
/// last layout. The plugin restores state during window creation (before
/// `setup`), so this runs afterwards and would otherwise override it.
fn size_main_window_for_display(app: &tauri::App) {
    let has_saved_state = app
        .path()
        .app_config_dir()
        .map(|dir| {
            dir.join(tauri_plugin_window_state::DEFAULT_FILENAME)
                .exists()
        })
        .unwrap_or(false);
    if has_saved_state {
        return;
    }

    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten());

    let (width, height) = match monitor {
        Some(monitor) => {
            let scale = monitor.scale_factor();
            let area = monitor.work_area().size.to_logical::<f64>(scale);
            let (fw, fh) = WINDOW_WORK_AREA_FRACTION;
            let (min_w, min_h, max_w, max_h) = WINDOW_SIZE_BOUNDS;
            (
                (area.width * fw)
                    .clamp(min_w, max_w)
                    .min(area.width - WINDOW_WORK_AREA_MARGIN)
                    .max(1.0),
                (area.height * fh)
                    .clamp(min_h, max_h)
                    .min(area.height - WINDOW_WORK_AREA_MARGIN)
                    .max(1.0),
            )
        }
        None => DEFAULT_WINDOW_SIZE,
    };

    let _ = window.set_size(tauri::LogicalSize::new(width, height));
    let _ = window.center();
}

/// One-time app setup: size the main window, open the telemetry store and
/// schedule the splash → main window handoff. Extracted from the builder chain
/// for the same reason as [`on_main_window_event`].
fn setup_app(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    size_main_window_for_display(app);

    // Open the telemetry time-series database in the app data dir.
    if let Ok(data_dir) = app.path().app_data_dir()
        && let Err(err) = support::init_telemetry_store(&data_dir.join("telemetry.db"))
    {
        eprintln!("[Telemetry] Failed to open store: {err}");
    }

    if let Err(err) = setup_tray(app.handle()) {
        eprintln!("[Tray] Failed to create tray icon: {err}");
    }

    let app_handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(8)).await;
        // The frontend normally hands off via `complete_startup`; this is only the
        // fallback for a frontend that never finished booting.
        if STARTUP_COMPLETED.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }

        if let Some(main_window) = app_handle.get_webview_window("main") {
            let _ = main_window.show();
            let _ = main_window.set_focus();
        }

        if let Some(splash_window) = app_handle.get_webview_window("splashscreen") {
            let _ = splash_window.close();
        }
    });

    Ok(())
}

/// Installs a lightweight stderr tracing subscriber so the in-process playit agent's
/// diagnostics (control-server connect / auth / registration) are visible when the
/// app is run from a console (`npm run dev`). Quiet by default — global `warn` plus
/// `info` for the playit crates — and fully overridable via the `RUST_LOG` env var.
fn init_tracing() {
    use tracing_subscriber::EnvFilter;

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("warn,playit_agent_core=info,playit_api_client=info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

pub fn run() {
    init_tracing();
    tauri::Builder::default()
        .manage(RuntimeState::default())
        .on_window_event(on_main_window_event)
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::SIZE
                        | tauri_plugin_window_state::StateFlags::POSITION,
                )
                .build(),
        )
        .setup(setup_app)
        .invoke_handler(tauri::generate_handler![
            forward_port_firewall,
            validate_path,
            get_local_ip,
            get_default_gateway,
            get_public_ip,
            get_system_memory_gb,
            detect_java_runtimes,
            download_java_runtime,
            download_server_jar,
            list_provider_versions,
            resolve_provider_version,
            search_modrinth_projects,
            get_modrinth_project,
            list_modrinth_project_versions,
            get_modrinth_tags,
            install_modrinth_file,
            install_modrinth_modpack,
            install_loader_server,
            initialize_server,
            import_server,
            sync_server_mserve_json,
            repair_server_mserve_json,
            scan_managed_server_config_files,
            read_managed_server_config_file,
            write_managed_server_config_file,
            apply_server_properties,
            set_server_icon,
            get_server_icon,
            read_server_icon_source,
            get_servers_storage,
            get_disk_space,
            read_networks_config,
            write_networks_config,
            read_server_network_file,
            write_server_network_file,
            get_default_servers_root_path,
            open_server_folder,
            open_server_path,
            delete_server_item,
            uninstall_server_item,
            export_server_world,
            create_server_backup,
            update_server_settings,
            update_server_backup_settings,
            set_server_java_installation,
            set_server_custom_flags,
            restore_server_backup,
            delete_server_backup,
            set_server_backup_locked,
            apply_server_backup_retention,
            preview_server_item_upload,
            upload_server_item,
            start_server,
            get_server_start_command,
            get_auto_ram_plan,
            stop_server,
            sleep_server,
            restart_server,
            force_kill_server,
            force_kill_all_servers,
            run_in_background,
            send_server_command,
            get_online_players,
            get_server_runtime,
            get_server_telemetry_history,
            scan_server_contents,
            set_server_item_active,
            delete_server,
            get_playit_status,
            start_playit_claim,
            disconnect_playit_account,
            set_server_tunnel,
            get_server_tunnel,
            set_server_upnp,
            get_server_upnp,
            set_server_rcon,
            get_server_rcon,
            check_upnp,
            complete_startup,
            confirm_close
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app_handle, event| {
            // When the main window is destroyed for background mode, the last
            // window closing would normally end the app. Veto that exit so the
            // Rust process (and every running server) stays alive behind the tray
            // icon. A real quit goes through `confirm_close` / the tray "Quit"
            // item, which call `std::process::exit` and bypass this guard.
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                api.prevent_exit();
            }
        });
}
