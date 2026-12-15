use super::super::{MserveProvider, SyncedMserveConfig};
use super::copy_jar_to_server_directory;
use super::proxy_config::ProxyKind;
use super::server_properties::read_property;
use super::{RAM_MODE_AUTO, RAM_MODE_MANUAL, normalize_ram_mode};
use serde::Deserialize;
use serde::de::{self, MapAccess, Visitor};
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Serializes every mserve.json write in this process, so two writes can never
/// interleave on disk. It does not make a caller's earlier read part of the
/// critical section: a whole-file writer that read mserve.json before a
/// concurrent `patch_mserve_json` can still overwrite the patched fields.
static MSERVE_JSON_WRITE_LOCK: Mutex<()> = Mutex::new(());

/// Writes `bytes` to `<directory>/mserve.json` via a temp file + rename, so a
/// crash mid-write can never leave a truncated config behind.
fn write_mserve_json_atomically(directory: &Path, bytes: &[u8]) -> Result<(), String> {
    let path = directory.join("mserve.json");
    let temp_path = directory.join("mserve.json.tmp");
    fs::write(&temp_path, bytes).map_err(|err| err.to_string())?;
    fs::rename(&temp_path, &path).map_err(|err| {
        let _ = fs::remove_file(&temp_path);
        err.to_string()
    })
}

/// Sets individual top-level fields in an existing `mserve.json`, leaving every
/// other field untouched (read → patch → atomic write, under the write lock).
pub(in crate::app) fn patch_mserve_json(
    directory: &Path,
    updates: &[(&str, Value)],
) -> Result<(), String> {
    let _guard = MSERVE_JSON_WRITE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let raw = fs::read_to_string(directory.join("mserve.json")).map_err(|err| err.to_string())?;
    let mut value: Value = serde_json::from_str(&raw).map_err(|err| err.to_string())?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| "mserve.json is not a JSON object.".to_string())?;
    for (key, update) in updates {
        object.insert((*key).to_string(), update.clone());
    }
    let out = serde_json::to_vec_pretty(&value).map_err(|err| err.to_string())?;
    write_mserve_json_atomically(directory, &out)
}

struct TopLevelObject(Map<String, Value>);

impl<'de> Deserialize<'de> for TopLevelObject {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct TopLevelObjectVisitor;

        impl<'de> Visitor<'de> for TopLevelObjectVisitor {
            type Value = TopLevelObject;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a JSON object")
            }

            fn visit_map<M>(self, mut access: M) -> Result<Self::Value, M::Error>
            where
                M: MapAccess<'de>,
            {
                let mut values = Map::new();

                while let Some((key, value)) = access.next_entry::<String, Value>()? {
                    if values.contains_key(&key) {
                        return Err(de::Error::custom(format!("Duplicate key found: {key}")));
                    }
                    values.insert(key, value);
                }

                Ok(TopLevelObject(values))
            }
        }

        deserializer.deserialize_map(TopLevelObjectVisitor)
    }
}

const ALL_SUPPORTED_TELEMETRY: [&str; 7] =
    ["list", "tps", "version", "online", "ram", "cpu", "provider"];

pub(in crate::app) fn default_auto_backup() -> Vec<String> {
    vec![]
}

pub(in crate::app) const BACKUP_SCOPE_ITEMS: [&str; 4] = ["worlds", "plugins", "mods", "configs"];

pub(in crate::app) fn default_backup_policy() -> String {
    "smart".to_string()
}

pub(in crate::app) fn default_backup_scope() -> Vec<String> {
    vec!["worlds".to_string()]
}

pub(in crate::app) fn normalize_backup_policy(raw: Option<&str>) -> String {
    match raw.map(str::trim) {
        Some("simple") => "simple".to_string(),
        _ => default_backup_policy(),
    }
}

/// Keeps only known scope items (in canonical order, deduped). An empty or
/// missing scope falls back to the default (worlds only) so a backup is never
/// silently empty.
pub(in crate::app) fn normalize_backup_scope(raw: Option<&[String]>) -> Vec<String> {
    let Some(items) = raw else {
        return default_backup_scope();
    };

    let output = BACKUP_SCOPE_ITEMS
        .iter()
        .filter(|known| items.iter().any(|item| item.trim() == **known))
        .map(std::string::ToString::to_string)
        .collect::<Vec<String>>();

    if output.is_empty() {
        default_backup_scope()
    } else {
        output
    }
}

/// Backup storage limit (GB) when none is given. The UI recommends one sized
/// from the drive; mirrored by `DEFAULT_STORAGE_LIMIT_GB` in
/// `src/lib/mserve-consts.ts`.
pub(in crate::app) const DEFAULT_STORAGE_LIMIT_GB: u32 = 50;

pub(in crate::app) fn default_custom_flags() -> Vec<String> {
    vec![]
}

pub(in crate::app) fn default_supported_telemetry() -> Vec<String> {
    ALL_SUPPORTED_TELEMETRY
        .iter()
        .map(std::string::ToString::to_string)
        .collect()
}

fn default_jdk_versions_for_provider(provider_name: &str) -> Vec<u32> {
    match provider_name {
        "velocity" | "bungeecord" | "forge" => vec![17, 21],
        _ => vec![21],
    }
}

fn normalize_provider_name(raw: &str) -> Option<String> {
    let normalized = raw.trim().to_lowercase();
    if normalized.is_empty() {
        return None;
    }

    if normalized.contains("purpur") {
        return Some("purpur".to_string());
    }
    if normalized.contains("paper") {
        return Some("paper".to_string());
    }
    if normalized.contains("folia") {
        return Some("folia".to_string());
    }
    if normalized.contains("fabric") {
        return Some("fabric".to_string());
    }
    // "neoforge" contains "forge", so it must be checked first.
    if normalized.contains("neoforge") {
        return Some("neoforge".to_string());
    }
    if normalized.contains("forge") {
        return Some("forge".to_string());
    }
    if normalized.contains("spigot") || normalized.contains("bukkit") {
        return Some("spigot".to_string());
    }
    if normalized.contains("velocity") {
        return Some("velocity".to_string());
    }
    if normalized.contains("bungeecord")
        || normalized.contains("bungee")
        || normalized.contains("waterfall")
    {
        return Some("bungeecord".to_string());
    }
    if normalized.contains("vanilla")
        || normalized.contains("mojang")
        || normalized.contains("minecraft")
    {
        return Some("vanilla".to_string());
    }

    None
}

pub(in crate::app) fn infer_provider_from_jar_file(file_name: &str) -> Option<String> {
    normalize_provider_name(file_name)
}

/// The first dotted numeric version in a jar name: `paper-1.20.1-196.jar` →
/// `1.20.1`, `minecraft_server.1.21.jar` → `1.21`.
pub(in crate::app) fn infer_version_from_jar_file(file_name: &str) -> Option<String> {
    let normalized = file_name.trim().to_lowercase();
    let stem = normalized.strip_suffix(".jar").unwrap_or(&normalized);

    for token in stem
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '.')
        .filter(|token| !token.is_empty())
    {
        // Skip a word prefix glued on with a dot (`server.1.21`), then keep the
        // run of numeric segments (`1.21`).
        let version = token
            .split('.')
            .skip_while(|segment| !segment.starts_with(|ch: char| ch.is_ascii_digit()))
            .take_while(|segment| {
                !segment.is_empty() && segment.chars().all(|ch| ch.is_ascii_digit())
            })
            .collect::<Vec<_>>();
        if version.len() >= 2 {
            return Some(version.join("."));
        }
    }

    None
}

/// The version and build in a Velocity jar name, the way downloads store them:
/// `velocity-3.4.0-SNAPSHOT-500.jar` → `3.4.0-SNAPSHOT-500`. `None` without a build.
fn infer_velocity_build(file_name: &str) -> Option<String> {
    let start = file_name.find(&infer_version_from_jar_file(file_name)?)?;
    let (full_version, _extension) = file_name[start..].rsplit_once('.')?;
    let (_family, build) = full_version.rsplit_once('-')?;
    (!build.is_empty() && build.chars().all(|ch| ch.is_ascii_digit()))
        .then(|| full_version.to_string())
}

pub(in crate::app) fn default_provider_for_file(file_name: &str) -> MserveProvider {
    let provider_name =
        infer_provider_from_jar_file(file_name).unwrap_or_else(|| "vanilla".to_string());
    let inferred_version = infer_version_from_jar_file(file_name).unwrap_or_default();
    let minecraft_version = if provider_name == "velocity" || provider_name == "bungeecord" {
        if inferred_version.is_empty() {
            "proxy".to_string()
        } else {
            inferred_version.clone()
        }
    } else {
        inferred_version.clone()
    };
    let provider_version = (provider_name == "velocity")
        .then(|| infer_velocity_build(file_name))
        .flatten()
        .unwrap_or(inferred_version);

    MserveProvider {
        name: provider_name.clone(),
        file: file_name.trim().to_string(),
        download_url: None,
        provider_version,
        minecraft_version,
        jdk_versions: default_jdk_versions_for_provider(&provider_name),
        supported_telemetry: default_supported_telemetry(),
        stable: true,
    }
}

pub(in crate::app) fn normalize_provider(
    provider: &MserveProvider,
    fallback_file: &str,
) -> MserveProvider {
    let fallback = default_provider_for_file(fallback_file);
    let name = normalize_provider_name(&provider.name).unwrap_or_else(|| fallback.name.clone());

    let file = provider
        .file
        .trim()
        .strip_prefix("./")
        .unwrap_or(provider.file.trim())
        .to_string();
    let file = if file.is_empty() {
        fallback.file.clone()
    } else {
        file
    };

    let provider_version = provider.provider_version.trim().to_string();
    let minecraft_version = provider.minecraft_version.trim().to_string();

    let mut jdk_versions: Vec<u32> = provider
        .jdk_versions
        .iter()
        .copied()
        .filter(|value| *value > 0)
        .collect();
    jdk_versions.sort_unstable();
    jdk_versions.dedup();
    if jdk_versions.is_empty() {
        jdk_versions = default_jdk_versions_for_provider(&name);
    }

    let supported_telemetry = if provider.supported_telemetry.is_empty() {
        fallback.supported_telemetry.clone()
    } else {
        provider.supported_telemetry.clone()
    };
    let download_url = provider
        .download_url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(std::string::ToString::to_string);

    MserveProvider {
        name,
        file,
        download_url,
        // Imports used to store only the `3.4.0` of `3.4.0-SNAPSHOT-500`.
        provider_version: if provider_version.is_empty()
            || fallback
                .provider_version
                .starts_with(&format!("{provider_version}-"))
        {
            fallback.provider_version
        } else {
            provider_version
        },
        minecraft_version: if minecraft_version.is_empty() {
            fallback.minecraft_version
        } else {
            minecraft_version
        },
        jdk_versions,
        supported_telemetry,
        stable: provider.stable,
    }
}

pub(in crate::app) fn default_telemetry_host() -> String {
    "127.0.0.1".to_string()
}

pub(in crate::app) fn detect_default_telemetry_port(directory: &Path) -> u16 {
    read_property(directory, "server-port")
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|port| *port > 0)
        .unwrap_or(25565)
}

/// The port a server from `provider_name` listens on according to its own files.
/// Only for a config without a `telemetry_port`: a saved one always wins.
pub(in crate::app) fn default_telemetry_port(directory: &Path, provider_name: &str) -> u16 {
    match ProxyKind::from_provider_name(provider_name) {
        Some(proxy) => proxy
            .read_bind(directory)
            .map_or_else(|| proxy.default_port(), |bind| bind.port),
        None => detect_default_telemetry_port(directory),
    }
}

pub(in crate::app) fn sanitize_telemetry_host(raw: Option<&serde_json::Value>) -> String {
    raw.and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map_or_else(default_telemetry_host, std::string::ToString::to_string)
}

pub(in crate::app) fn sanitize_telemetry_port(
    directory: &Path,
    provider_name: &str,
    raw: Option<&serde_json::Value>,
) -> u16 {
    let parsed = raw
        .and_then(serde_json::Value::as_u64)
        .and_then(|value| u16::try_from(value).ok())
        .filter(|value| *value > 0);

    parsed.unwrap_or_else(|| default_telemetry_port(directory, provider_name))
}

pub(in crate::app) fn generate_server_id() -> String {
    let stamp = chrono::Utc::now()
        .timestamp_nanos_opt()
        .unwrap_or_else(|| chrono::Utc::now().timestamp_micros());
    format!("srv-{stamp}")
}

fn sanitize_provider(raw: Option<&serde_json::Value>, fallback_file: &str) -> MserveProvider {
    let fallback = default_provider_for_file(fallback_file);
    let Some(value) = raw else {
        return fallback;
    };
    let Some(object) = value.as_object() else {
        return fallback;
    };

    let raw_name = object
        .get("name")
        .and_then(|entry| entry.as_str())
        .unwrap_or(&fallback.name);
    let name = normalize_provider_name(raw_name).unwrap_or_else(|| fallback.name.clone());

    let file = object
        .get("file")
        .and_then(|entry| entry.as_str())
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .unwrap_or(fallback_file)
        .to_string();

    let download_url = object
        .get("download_url")
        .and_then(|entry| entry.as_str())
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(std::string::ToString::to_string);

    let provider_version = object
        .get("provider_version")
        .and_then(|entry| entry.as_str())
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map_or_else(
            || fallback.provider_version.clone(),
            std::string::ToString::to_string,
        );

    let minecraft_version = object
        .get("minecraft_version")
        .and_then(|entry| entry.as_str())
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map_or_else(
            || fallback.minecraft_version.clone(),
            std::string::ToString::to_string,
        );

    let jdk_versions = object
        .get("jdk_versions")
        .and_then(|entry| entry.as_array())
        .map_or_else(
            || fallback.jdk_versions.clone(),
            |items| {
                items
                    .iter()
                    .filter_map(serde_json::Value::as_u64)
                    .filter_map(|item| u32::try_from(item).ok())
                    .collect::<Vec<u32>>()
            },
        );

    let supported_telemetry = object
        .get("supported_telemetry")
        .and_then(|entry| entry.as_array())
        .map_or_else(default_supported_telemetry, |items| {
            items
                .iter()
                .filter_map(|item| item.as_str())
                .map(std::string::ToString::to_string)
                .collect::<Vec<String>>()
        });

    let stable = object
        .get("stable")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(true);

    normalize_provider(
        &MserveProvider {
            name,
            file,
            download_url,
            provider_version,
            minecraft_version,
            jdk_versions,
            supported_telemetry,
            stable,
        },
        fallback_file,
    )
}

/// Default sleeping-server MOTD (legacy-§ colors), shared by config defaults and
/// the runtime so a sleep-enabled server with no custom MOTD renders consistently.
pub(in crate::app) const DEFAULT_SLEEP_MOTD: &str = "§eSleeping. §7Join to wake this server";
/// Default idle window (minutes with no players) before a server sleeps.
pub(in crate::app) const DEFAULT_SLEEP_IDLE_MINUTES: u32 = 15;

pub(in crate::app) fn default_synced_config(directory: &Path) -> SyncedMserveConfig {
    let fallback_file =
        find_first_jar_file_name(directory).unwrap_or_else(|| "server.jar".to_string());
    let provider = default_provider_for_file(&fallback_file);
    SyncedMserveConfig {
        id: generate_server_id(),
        file: fallback_file,
        ram: 4.0,
        // A config mserve creates from scratch (import without mserve.json) sizes
        // itself; an existing file without the key keeps its fixed heap (below).
        ram_mode: RAM_MODE_AUTO.to_string(),
        storage_limit: DEFAULT_STORAGE_LIMIT_GB,
        auto_backup: default_auto_backup(),
        auto_backup_interval: 120,
        backup_policy: default_backup_policy(),
        backup_max_count: 0,
        backup_max_age_days: 0,
        backup_scope: default_backup_scope(),
        auto_restart: false,
        sleep_enabled: false,
        sleep_idle_minutes: DEFAULT_SLEEP_IDLE_MINUTES,
        sleep_motd: DEFAULT_SLEEP_MOTD.to_string(),
        custom_flags: default_custom_flags(),
        java_installation: None,
        telemetry_host: default_telemetry_host(),
        telemetry_port: default_telemetry_port(directory, &provider.name),
        provider,
        created_at: chrono::Local::now().to_rfc3339(),
        tunnel_enabled: false,
        tunnel_id: None,
        tunnel_address: None,
        upnp_enabled: false,
        rcon_enabled: true,
    }
}

pub(in crate::app) fn find_first_jar_file_name(directory: &Path) -> Option<String> {
    if let Ok(entries) = fs::read_dir(directory) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
                continue;
            };
            if name.to_lowercase().ends_with(".jar") {
                return Some(name.to_string());
            }
        }
    }

    None
}

/// Keeps the known auto-backup triggers (`interval`, `on_close`, `on_start`),
/// deduped, in input order.
pub(in crate::app) fn normalize_auto_backup_modes(
    modes: impl IntoIterator<Item = String>,
) -> Vec<String> {
    let mut output: Vec<String> = Vec::new();
    for mode in modes {
        if matches!(mode.as_str(), "interval" | "on_close" | "on_start") && !output.contains(&mode)
        {
            output.push(mode);
        }
    }
    output
}

pub(in crate::app) fn normalize_auto_backup(
    raw: Option<&serde_json::Value>,
) -> Option<Vec<String>> {
    let Some(value) = raw else {
        return Some(default_auto_backup());
    };

    let items = value.as_array()?;
    Some(normalize_auto_backup_modes(
        items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_string)),
    ))
}

pub(in crate::app) fn normalize_custom_flags(
    flags: impl IntoIterator<Item = String>,
) -> Vec<String> {
    let mut output = Vec::new();

    for flag in flags {
        let trimmed = flag.trim();
        if trimmed.is_empty() {
            continue;
        }

        if output.iter().any(|existing: &String| existing == trimmed) {
            continue;
        }

        output.push(trimmed.to_string());
    }

    output
}

pub(in crate::app) fn sanitize_custom_flags(raw: Option<&serde_json::Value>) -> Vec<String> {
    let Some(value) = raw else {
        return default_custom_flags();
    };

    let Some(items) = value.as_array() else {
        return default_custom_flags();
    };

    let flags = items
        .iter()
        .filter_map(|item| item.as_str().map(std::string::ToString::to_string));

    normalize_custom_flags(flags)
}

/// Narrows a JSON integer to `u32`, saturating instead of wrapping.
fn saturating_u32(value: u64) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

pub(in crate::app) fn sanitize_mserve_value_config(
    directory: &Path,
    object: &serde_json::Map<String, serde_json::Value>,
) -> SyncedMserveConfig {
    let mut config = default_synced_config(directory);

    let normalized_id = object
        .get("id")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map_or_else(generate_server_id, std::string::ToString::to_string);

    let normalized_file = object
        .get("file")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.to_lowercase().ends_with(".jar"))
        .map(std::string::ToString::to_string)
        .or_else(|| find_first_jar_file_name(directory))
        .unwrap_or_else(|| "server.jar".to_string());

    let normalized_ram = object
        .get("ram")
        .and_then(serde_json::Value::as_f64)
        .filter(|value| value.is_finite())
        .map_or(4.0, |value| value.max(0.25));

    let normalized_ram_mode = normalize_ram_mode(
        object.get("ram_mode").and_then(|value| value.as_str()),
        RAM_MODE_MANUAL,
    );

    let normalized_storage_limit = object
        .get("storage_limit")
        .and_then(serde_json::Value::as_u64)
        .map_or(DEFAULT_STORAGE_LIMIT_GB, |value| {
            saturating_u32(value).max(1)
        });

    let normalized_auto_backup =
        normalize_auto_backup(object.get("auto_backup")).unwrap_or_else(default_auto_backup);

    let normalized_interval = object
        .get("auto_backup_interval")
        .and_then(serde_json::Value::as_u64)
        .map_or(120, |value| saturating_u32(value).max(1));

    let normalized_backup_policy =
        normalize_backup_policy(object.get("backup_policy").and_then(|value| value.as_str()));

    let normalized_backup_max_count = object
        .get("backup_max_count")
        .and_then(serde_json::Value::as_u64)
        .map_or(0, saturating_u32);

    let normalized_backup_max_age_days = object
        .get("backup_max_age_days")
        .and_then(serde_json::Value::as_u64)
        .map_or(0, saturating_u32);

    let raw_backup_scope = object
        .get("backup_scope")
        .and_then(|value| value.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str())
                .map(std::string::ToString::to_string)
                .collect::<Vec<String>>()
        });
    let normalized_backup_scope = normalize_backup_scope(raw_backup_scope.as_deref());

    let normalized_auto_restart = object
        .get("auto_restart")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);

    let normalized_sleep_enabled = object
        .get("sleep_enabled")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);

    let normalized_sleep_idle_minutes = object
        .get("sleep_idle_minutes")
        .and_then(serde_json::Value::as_u64)
        .map_or(DEFAULT_SLEEP_IDLE_MINUTES, |value| {
            saturating_u32(value).max(1)
        });

    // Kept verbatim — leading spaces are the MOTD editor's alignment padding.
    let normalized_sleep_motd = object
        .get("sleep_motd")
        .and_then(|value| value.as_str())
        .filter(|value| !value.trim().is_empty())
        .map_or_else(
            || DEFAULT_SLEEP_MOTD.to_string(),
            std::string::ToString::to_string,
        );

    let normalized_custom_flags = sanitize_custom_flags(object.get("custom_flags"));

    let normalized_java_installation = object
        .get("java_installation")
        .and_then(|value| value.as_str())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        // A bare `java` is the legacy "use system PATH" sentinel. Treat it as
        // automatic so the frontend resolves a real, compatible runtime instead.
        .filter(|value| {
            !value.eq_ignore_ascii_case("java") && !value.eq_ignore_ascii_case("java.exe")
        });

    let normalized_provider = sanitize_provider(object.get("provider"), &normalized_file);

    let normalized_telemetry_host = sanitize_telemetry_host(object.get("telemetry_host"));

    let normalized_telemetry_port = sanitize_telemetry_port(
        directory,
        &normalized_provider.name,
        object.get("telemetry_port"),
    );

    let normalized_created_at = object
        .get("created_at")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map_or_else(
            || chrono::Local::now().to_rfc3339(),
            std::string::ToString::to_string,
        );

    let normalized_tunnel_enabled = object
        .get("tunnel_enabled")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);

    let normalized_tunnel_id = object
        .get("tunnel_id")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(std::string::ToString::to_string);

    let normalized_tunnel_address = object
        .get("tunnel_address")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(std::string::ToString::to_string);

    let normalized_upnp_enabled = object
        .get("upnp_enabled")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);

    // On unless the user turned it off: older files without the key keep RCON.
    let normalized_rcon_enabled = object
        .get("rcon_enabled")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(true);

    config.file = normalized_file;
    config.id = normalized_id;
    config.ram = normalized_ram;
    config.ram_mode = normalized_ram_mode;
    config.storage_limit = normalized_storage_limit;
    config.auto_backup = normalized_auto_backup;
    config.auto_backup_interval = normalized_interval;
    config.backup_policy = normalized_backup_policy;
    config.backup_max_count = normalized_backup_max_count;
    config.backup_max_age_days = normalized_backup_max_age_days;
    config.backup_scope = normalized_backup_scope;
    config.auto_restart = normalized_auto_restart;
    config.sleep_enabled = normalized_sleep_enabled;
    config.sleep_idle_minutes = normalized_sleep_idle_minutes;
    config.sleep_motd = normalized_sleep_motd;
    config.custom_flags = normalized_custom_flags;
    config.java_installation = normalized_java_installation;
    config.provider = normalized_provider;
    config.telemetry_host = normalized_telemetry_host;
    config.telemetry_port = normalized_telemetry_port;
    config.created_at = normalized_created_at;
    config.tunnel_enabled = normalized_tunnel_enabled;
    config.tunnel_id = normalized_tunnel_id;
    config.tunnel_address = normalized_tunnel_address;
    config.upnp_enabled = normalized_upnp_enabled;
    config.rcon_enabled = normalized_rcon_enabled;

    config
}

pub(in crate::app) fn synced_mserve_json_value(config: &SyncedMserveConfig) -> serde_json::Value {
    serde_json::json!({
        "id": config.id,
        "file": config.file,
        "ram": config.ram.max(0.25),
        "ram_mode": config.ram_mode,
        "storage_limit": config.storage_limit.max(1),
        "auto_backup": config.auto_backup,
        "auto_backup_interval": config.auto_backup_interval.max(1),
        "backup_policy": config.backup_policy,
        "backup_max_count": config.backup_max_count,
        "backup_max_age_days": config.backup_max_age_days,
        "backup_scope": config.backup_scope,
        "auto_restart": config.auto_restart,
        "sleep_enabled": config.sleep_enabled,
        "sleep_idle_minutes": config.sleep_idle_minutes.max(1),
        "sleep_motd": config.sleep_motd,
        "custom_flags": config.custom_flags,
        "java_installation": config.java_installation,
        "provider": config.provider,
        "telemetry_host": config.telemetry_host,
        "telemetry_port": config.telemetry_port,
        "created_at": config.created_at,
        "tunnel_enabled": config.tunnel_enabled,
        "tunnel_id": config.tunnel_id,
        "tunnel_address": config.tunnel_address,
        "upnp_enabled": config.upnp_enabled,
        "rcon_enabled": config.rcon_enabled,
    })
}

/// Every top-level key this version of mserve reads and writes.
const MSERVE_JSON_KEYS: [&str; 26] = [
    "id",
    "file",
    "ram",
    "ram_mode",
    "storage_limit",
    "auto_backup",
    "auto_backup_interval",
    "backup_policy",
    "backup_max_count",
    "backup_max_age_days",
    "backup_scope",
    "auto_restart",
    "sleep_enabled",
    "sleep_idle_minutes",
    "sleep_motd",
    "custom_flags",
    "java_installation",
    "provider",
    "telemetry_host",
    "telemetry_port",
    "created_at",
    "tunnel_enabled",
    "tunnel_id",
    "tunnel_address",
    "upnp_enabled",
    "rcon_enabled",
];

/// Top-level entries this version doesn't know, such as a key a newer mserve
/// added. They are ignored on read and written back untouched, so opening a
/// server in an older (or newer) mserve never breaks or strips its config.
pub(in crate::app) fn unknown_mserve_json_entries(
    object: &Map<String, Value>,
) -> Map<String, Value> {
    object
        .iter()
        .filter(|(key, _)| !MSERVE_JSON_KEYS.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// The file contents for `config`, keeping `unknown` entries after the known ones.
fn mserve_json_value_with_unknown(
    config: &SyncedMserveConfig,
    unknown: &Map<String, Value>,
) -> Value {
    let mut value = synced_mserve_json_value(config);
    if let Some(object) = value.as_object_mut() {
        for (key, entry) in unknown {
            object.entry(key.clone()).or_insert_with(|| entry.clone());
        }
    }
    value
}

/// What `write_synced_mserve_json` would write for `config` over a file that
/// holds `existing`.
pub(in crate::app) fn synced_mserve_json_string(
    config: &SyncedMserveConfig,
    existing: &Map<String, Value>,
) -> Result<String, String> {
    serde_json::to_string_pretty(&mserve_json_value_with_unknown(
        config,
        &unknown_mserve_json_entries(existing),
    ))
    .map_err(|err| err.to_string())
}

/// Writes the whole config, keeping any keys this version doesn't know from
/// the file it replaces.
pub(in crate::app) fn write_synced_mserve_json(
    directory: &Path,
    config: &SyncedMserveConfig,
) -> Result<(), String> {
    let _guard = MSERVE_JSON_WRITE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let unknown = fs::read_to_string(directory.join("mserve.json"))
        .ok()
        .and_then(|raw| parse_mserve_top_level_object(&raw).ok())
        .map(|object| unknown_mserve_json_entries(&object))
        .unwrap_or_default();
    let bytes = serde_json::to_vec_pretty(&mserve_json_value_with_unknown(config, &unknown))
        .map_err(|err| err.to_string())?;
    write_mserve_json_atomically(directory, &bytes)
}

pub(in crate::app) fn has_required_mserve_json_fields(
    object: &serde_json::Map<String, serde_json::Value>,
) -> bool {
    if object
        .get("id")
        .and_then(|value| value.as_str())
        .is_none_or(|value| value.trim().is_empty())
    {
        return false;
    }

    if object
        .get("file")
        .and_then(|value| value.as_str())
        .is_none_or(|value| value.trim().is_empty() || !value.to_lowercase().ends_with(".jar"))
    {
        return false;
    }

    if object
        .get("ram")
        .and_then(serde_json::Value::as_f64)
        .is_none()
    {
        return false;
    }

    if object
        .get("storage_limit")
        .and_then(serde_json::Value::as_u64)
        .is_none()
    {
        return false;
    }

    if object
        .get("auto_backup")
        .and_then(|value| value.as_array())
        .is_none()
    {
        return false;
    }

    if object
        .get("auto_backup_interval")
        .and_then(serde_json::Value::as_u64)
        .is_none()
    {
        return false;
    }

    if object
        .get("auto_restart")
        .and_then(serde_json::Value::as_bool)
        .is_none()
    {
        return false;
    }

    if object
        .get("provider")
        .and_then(|value| value.as_object())
        .is_none()
    {
        return false;
    }

    object
        .get("created_at")
        .and_then(|value| value.as_str())
        .is_some_and(|value| !value.trim().is_empty())
}

pub(in crate::app) fn parse_mserve_top_level_object(
    raw: &str,
) -> Result<Map<String, Value>, String> {
    let parsed: TopLevelObject = serde_json::from_str(raw).map_err(|err| err.to_string())?;
    Ok(parsed.0)
}

pub(in crate::app) fn resolve_repair_file(
    directory: &Path,
    raw_file: &str,
) -> Result<String, String> {
    let trimmed = raw_file.trim();
    if trimmed.is_empty() {
        return Ok(find_first_jar_file_name(directory).unwrap_or_else(|| "server.jar".to_string()));
    }

    let input_path = PathBuf::from(trimmed);

    if input_path.is_absolute() || input_path.components().count() > 1 {
        if !trimmed.to_lowercase().ends_with(".jar") {
            return Err("Server file must be a .jar file.".to_string());
        }

        // A jar that can't be copied in would leave mserve.json pointing at a
        // file the server directory doesn't have, so surface the failure.
        let (copied_file, _) = copy_jar_to_server_directory(directory, trimmed)?;
        return Ok(copied_file);
    }

    if !trimmed.to_lowercase().ends_with(".jar") {
        return Err("Server file must be a .jar file.".to_string());
    }

    Ok(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn patch_mserve_json_sets_only_the_given_fields() {
        let dir = std::env::temp_dir().join(format!("mserve-patch-json-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("mserve.json"),
            r#"{"id":"abc","telemetry_port":25565,"tunnel_enabled":false}"#,
        )
        .unwrap();

        super::patch_mserve_json(
            &dir,
            &[
                ("telemetry_port", serde_json::json!(25566)),
                ("tunnel_id", serde_json::json!("t-1")),
            ],
        )
        .unwrap();

        let value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("mserve.json")).unwrap())
                .unwrap();
        assert_eq!(value["id"], "abc");
        assert_eq!(value["telemetry_port"], 25566);
        assert_eq!(value["tunnel_id"], "t-1");
        assert_eq!(value["tunnel_enabled"], false);
        assert!(!dir.join("mserve.json.tmp").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn telemetry_port_tolerates_spaces_around_the_separator() {
        // Regression: the old hand-rolled parser required `server-port=`.
        let dir = std::env::temp_dir().join(format!("mserve-port-spaces-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("server.properties"), "server-port = 25570\n").unwrap();
        assert_eq!(super::detect_default_telemetry_port(&dir), 25570);
        let _ = std::fs::remove_dir_all(dir);
    }

    use super::*;
    use serde_json::json;

    #[test]
    fn telemetry_port_follows_the_effective_server_port() {
        let dir = tempfile::tempdir().unwrap();
        for (properties, port) in [
            ("server-port=25565\nserver-port=25570\n", 25570),
            // mserve ignores the space, although Minecraft doesn't.
            ("server-port=25570 \n", 25570),
            ("Server-Port=25570\n", 25565),
        ] {
            std::fs::write(dir.path().join("server.properties"), properties).unwrap();
            assert_eq!(
                detect_default_telemetry_port(dir.path()),
                port,
                "{properties}"
            );
        }
    }

    #[test]
    fn auto_backup_modes_keep_known_triggers_once() {
        assert_eq!(
            normalize_auto_backup_modes(vec![
                "on_start".to_string(),
                "bogus".to_string(),
                "interval".to_string(),
                "on_start".to_string(),
            ]),
            vec!["on_start".to_string(), "interval".to_string()]
        );
    }

    #[test]
    fn oversized_integers_saturate_instead_of_wrapping() {
        let dir = tempfile::tempdir().unwrap();
        let object =
            json!({ "sleep_idle_minutes": 4_294_967_296_u64, "storage_limit": 4_294_967_296_u64 });
        let config = sanitize_mserve_value_config(dir.path(), object.as_object().unwrap());
        assert_eq!(config.sleep_idle_minutes, u32::MAX);
        assert_eq!(config.storage_limit, u32::MAX);
    }

    #[test]
    fn repair_file_errors_when_the_jar_cannot_be_copied() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("elsewhere").join("paper.jar");
        assert!(resolve_repair_file(dir.path(), &missing.to_string_lossy()).is_err());
    }

    #[test]
    fn normalize_custom_flags_trims_and_dedupes() {
        let normalized = normalize_custom_flags(vec![
            " --nogui ".to_string(),
            " ".to_string(),
            "--nogui".to_string(),
            "--world-dir worlds/main".to_string(),
            "  --world-dir worlds/main  ".to_string(),
        ]);

        assert_eq!(
            normalized,
            vec!["--nogui".to_string(), "--world-dir worlds/main".to_string()]
        );
    }

    #[test]
    fn sanitize_custom_flags_defaults_when_missing() {
        assert_eq!(sanitize_custom_flags(None), default_custom_flags());
    }

    #[test]
    fn sanitize_custom_flags_defaults_when_not_array() {
        let value = json!("--nogui");
        assert_eq!(sanitize_custom_flags(Some(&value)), default_custom_flags());
    }

    #[test]
    fn sanitize_custom_flags_preserves_explicit_empty_array() {
        let value = json!([]);
        assert!(sanitize_custom_flags(Some(&value)).is_empty());
    }

    // --- provider name inference / normalization ---

    #[test]
    fn infers_provider_from_jar_filename() {
        assert_eq!(
            infer_provider_from_jar_file("paper-1.20.1-196.jar").as_deref(),
            Some("paper")
        );
        assert_eq!(
            infer_provider_from_jar_file("folia-1.20.4-15.jar").as_deref(),
            Some("folia")
        );
        assert_eq!(
            infer_provider_from_jar_file("purpur-1.21.8-2497.jar").as_deref(),
            Some("purpur")
        );
        assert_eq!(
            infer_provider_from_jar_file("velocity-3.3.0-SNAPSHOT.jar").as_deref(),
            Some("velocity")
        );
        assert_eq!(
            infer_provider_from_jar_file("spigot-1.19.4.jar").as_deref(),
            Some("spigot")
        );
        assert_eq!(
            infer_provider_from_jar_file("waterfall-1.20.jar").as_deref(),
            Some("bungeecord")
        );
        assert_eq!(
            infer_provider_from_jar_file("minecraft_server.1.21.jar").as_deref(),
            Some("vanilla")
        );
    }

    #[test]
    fn modded_jars_infer_their_loader_provider() {
        assert_eq!(
            infer_provider_from_jar_file("fabric-server-launch.jar").as_deref(),
            Some("fabric")
        );
        // "neoforge" contains "forge" — must resolve to neoforge, not forge.
        assert_eq!(
            infer_provider_from_jar_file("neoforge-21.1.77-installer.jar").as_deref(),
            Some("neoforge")
        );
        assert_eq!(
            infer_provider_from_jar_file("forge-1.20.1-47.2.0.jar").as_deref(),
            Some("forge")
        );
    }

    #[test]
    fn unknown_jar_has_no_inferred_provider() {
        assert_eq!(infer_provider_from_jar_file("custom-server.jar"), None);
        assert_eq!(infer_provider_from_jar_file("server.jar"), None);
        assert_eq!(infer_provider_from_jar_file("   "), None);
    }

    #[test]
    fn infers_version_token_from_jar_filename() {
        assert_eq!(
            infer_version_from_jar_file("fabric 1.20.1 server.jar").as_deref(),
            Some("1.20.1")
        );
        // No dotted numeric token -> None.
        assert_eq!(infer_version_from_jar_file("server.jar"), None);
        assert_eq!(infer_version_from_jar_file("24w14a.jar"), None);
    }

    #[test]
    fn infers_version_from_provider_style_jar_names() {
        assert_eq!(
            infer_version_from_jar_file("paper-1.20.1-196.jar").as_deref(),
            Some("1.20.1")
        );
        assert_eq!(
            infer_version_from_jar_file("minecraft_server.1.21.jar").as_deref(),
            Some("1.21")
        );
        assert_eq!(
            infer_version_from_jar_file("fabric-server-mc.1.21.1-loader.0.16.9-launcher.1.0.1.jar")
                .as_deref(),
            Some("1.21.1")
        );
        // A bare build number is not a version.
        assert_eq!(infer_version_from_jar_file("bungeecord-1922.jar"), None);
    }

    #[test]
    fn default_provider_for_unknown_file_is_vanilla() {
        let provider = default_provider_for_file("custom-server.jar");
        assert_eq!(provider.name, "vanilla");
        assert_eq!(provider.file, "custom-server.jar");
        assert!(provider.stable);
    }

    #[test]
    fn proxy_provider_without_version_gets_proxy_marker() {
        let provider = default_provider_for_file("velocity.jar");
        assert_eq!(provider.name, "velocity");
        assert_eq!(provider.minecraft_version, "proxy");
        // Velocity/BungeeCord get the 17 + 21 JDK set.
        assert_eq!(provider.jdk_versions, vec![17, 21]);
    }

    #[test]
    fn a_velocity_jar_keeps_its_snapshot_and_build() {
        // BUG-053: import kept only `3.4.0`, which the update check can't compare.
        for (file, version) in [
            ("velocity-3.4.0-SNAPSHOT-500.jar", "3.4.0-SNAPSHOT-500"),
            ("velocity-3.4.0-566.jar", "3.4.0-566"),
            // Without a build number there is nothing more to keep.
            ("velocity-3.4.0-SNAPSHOT.jar", "3.4.0"),
            ("velocity-3.4.0.jar", "3.4.0"),
        ] {
            let provider = default_provider_for_file(file);
            assert_eq!(provider.provider_version, version, "{file}");
            assert_eq!(provider.minecraft_version, "3.4.0", "{file}");
        }
        let unversioned = default_provider_for_file("velocity-500.jar");
        assert_eq!(unversioned.provider_version, "");
        // Other providers store the Minecraft version, as before.
        let paper = default_provider_for_file("paper-1.20.1-196.jar");
        assert_eq!(paper.provider_version, "1.20.1");
    }

    #[test]
    fn an_already_imported_velocity_server_gets_its_build_back() {
        // BUG-053: servers imported before the fix have `3.4.0` stored.
        let version_for = |stored: &str| {
            let raw = json!({ "name": "velocity", "provider_version": stored });
            sanitize_provider(Some(&raw), "velocity-3.4.0-SNAPSHOT-500.jar").provider_version
        };
        assert_eq!(version_for("3.4.0"), "3.4.0-SNAPSHOT-500");
        // An update keeps the jar's old name, so a stored build always wins.
        assert_eq!(version_for("3.4.0-SNAPSHOT-520"), "3.4.0-SNAPSHOT-520");
        assert_eq!(version_for("3.5.0"), "3.5.0");
    }

    #[test]
    fn sanitize_round_trips_tunnel_fields() {
        let dir = tempfile::tempdir().unwrap();
        let object = json!({
            "tunnel_enabled": true,
            "tunnel_id": " abc-123 ",
            "tunnel_address": "purple-cat.at.ply.gg",
        });
        let map = object.as_object().unwrap().clone();

        let config = sanitize_mserve_value_config(dir.path(), &map);
        assert!(config.tunnel_enabled);
        assert_eq!(config.tunnel_id.as_deref(), Some("abc-123"));
        assert_eq!(
            config.tunnel_address.as_deref(),
            Some("purple-cat.at.ply.gg")
        );

        // Round-trips back out through the serializer.
        let value = synced_mserve_json_value(&config);
        assert_eq!(value["tunnel_enabled"], json!(true));
        assert_eq!(value["tunnel_id"], json!("abc-123"));
        assert_eq!(value["tunnel_address"], json!("purple-cat.at.ply.gg"));
    }

    #[test]
    fn tunnel_fields_default_when_absent() {
        let dir = tempfile::tempdir().unwrap();
        let map = serde_json::Map::new();

        let config = sanitize_mserve_value_config(dir.path(), &map);
        assert!(!config.tunnel_enabled);
        assert!(config.tunnel_id.is_none());
        assert!(config.tunnel_address.is_none());
    }

    #[test]
    fn tunnel_keys_are_allowed() {
        let object = json!({
            "id": "srv-1", "file": "server.jar", "ram": 4.0, "storage_limit": 200,
            "tunnel_enabled": true, "tunnel_id": "x", "tunnel_address": "y",
        });
        let map = object.as_object().unwrap().clone();
        assert!(unknown_mserve_json_entries(&map).is_empty());
    }

    #[test]
    fn sleep_fields_default_when_absent() {
        let dir = tempfile::tempdir().unwrap();
        let config = sanitize_mserve_value_config(dir.path(), &serde_json::Map::new());
        assert!(!config.sleep_enabled);
        assert_eq!(config.sleep_idle_minutes, DEFAULT_SLEEP_IDLE_MINUTES);
        assert_eq!(config.sleep_motd, DEFAULT_SLEEP_MOTD);
    }

    #[test]
    fn sleep_fields_round_trip_and_clamp() {
        let dir = tempfile::tempdir().unwrap();
        let object = json!({
            "sleep_enabled": true,
            "sleep_idle_minutes": 0, // clamps up to 1
            // Leading spaces are alignment padding from the MOTD editor, not noise.
            "sleep_motd": "  Nap time",
        });
        let map = object.as_object().unwrap().clone();
        let config = sanitize_mserve_value_config(dir.path(), &map);
        assert!(config.sleep_enabled);
        assert_eq!(config.sleep_idle_minutes, 1);
        assert_eq!(config.sleep_motd, "  Nap time");

        let value = synced_mserve_json_value(&config);
        assert_eq!(value["sleep_enabled"], json!(true));
        assert_eq!(value["sleep_idle_minutes"], json!(1));
        assert_eq!(value["sleep_motd"], json!("  Nap time"));
    }

    #[test]
    fn rcon_stays_on_unless_turned_off() {
        let dir = tempfile::tempdir().unwrap();
        // An older mserve.json without the key keeps RCON on.
        let config = sanitize_mserve_value_config(dir.path(), &serde_json::Map::new());
        assert!(config.rcon_enabled);
        assert!(default_synced_config(dir.path()).rcon_enabled);

        let object = json!({ "rcon_enabled": false });
        let map = object.as_object().unwrap().clone();
        assert!(unknown_mserve_json_entries(&map).is_empty());
        let config = sanitize_mserve_value_config(dir.path(), &map);
        assert!(!config.rcon_enabled);
        assert_eq!(
            synced_mserve_json_value(&config)["rcon_enabled"],
            json!(false)
        );
    }

    #[test]
    fn blank_sleep_motd_falls_back_to_default() {
        let dir = tempfile::tempdir().unwrap();
        let object = json!({ "sleep_motd": "   " });
        let map = object.as_object().unwrap().clone();
        let config = sanitize_mserve_value_config(dir.path(), &map);
        assert_eq!(config.sleep_motd, DEFAULT_SLEEP_MOTD);
    }

    #[test]
    fn ram_mode_defaults_to_manual_for_existing_files_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        // A file written before auto RAM keeps its fixed heap.
        let config = sanitize_mserve_value_config(dir.path(), &serde_json::Map::new());
        assert_eq!(config.ram_mode, "manual");

        let object = json!({ "ram": 6.0, "ram_mode": "auto" });
        let config = sanitize_mserve_value_config(dir.path(), object.as_object().unwrap());
        assert_eq!(config.ram_mode, "auto");
        assert_eq!(synced_mserve_json_value(&config)["ram_mode"], json!("auto"));

        let object = json!({ "ram_mode": "bogus" });
        let config = sanitize_mserve_value_config(dir.path(), object.as_object().unwrap());
        assert_eq!(config.ram_mode, "manual");

        let keys = json!({ "id": "srv-1", "ram_mode": "auto" });
        assert!(unknown_mserve_json_entries(keys.as_object().unwrap()).is_empty());
    }

    #[test]
    fn a_fresh_default_config_sizes_itself() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(default_synced_config(dir.path()).ram_mode, "auto");
    }

    #[test]
    fn unknown_keys_are_ignored_and_kept_on_rewrite() {
        let dir = tempfile::tempdir().unwrap();
        // A file from a newer mserve, with a key this version doesn't know.
        let raw = json!({
            "id": "srv-1", "file": "server.jar", "ram": 4.0, "storage_limit": 50,
            "future_setting": { "level": 3 },
        });
        let object = raw.as_object().unwrap().clone();
        assert_eq!(
            unknown_mserve_json_entries(&object)
                .keys()
                .collect::<Vec<_>>(),
            ["future_setting"]
        );
        fs::write(dir.path().join("mserve.json"), raw.to_string()).unwrap();

        let mut config = sanitize_mserve_value_config(dir.path(), &object);
        config.ram = 6.0;
        write_synced_mserve_json(dir.path(), &config).unwrap();

        let written: Value =
            serde_json::from_str(&fs::read_to_string(dir.path().join("mserve.json")).unwrap())
                .unwrap();
        assert_eq!(written["ram"], json!(6.0));
        assert_eq!(written["future_setting"], json!({ "level": 3 }));
        // The sync comparison sees the same bytes, so it doesn't rewrite forever.
        let written_object = written.as_object().unwrap().clone();
        assert_eq!(
            synced_mserve_json_string(&config, &written_object).unwrap(),
            serde_json::to_string_pretty(&written).unwrap()
        );
    }

    #[test]
    fn sleep_keys_are_allowed() {
        let object = json!({
            "id": "srv-1", "file": "server.jar", "ram": 4.0, "storage_limit": 200,
            "sleep_enabled": true, "sleep_idle_minutes": 10, "sleep_motd": "z",
        });
        let map = object.as_object().unwrap().clone();
        assert!(unknown_mserve_json_entries(&map).is_empty());
    }

    #[test]
    fn normalize_provider_dedupes_and_sorts_jdks() {
        let raw = MserveProvider {
            name: "PaperMC".to_string(),
            file: "./paper-1.20.1-196.jar".to_string(),
            download_url: None,
            provider_version: " 196 ".to_string(),
            minecraft_version: " 1.20.1 ".to_string(),
            jdk_versions: vec![21, 0, 17, 21, 16],
            supported_telemetry: vec![],
            stable: true,
        };
        let normalized = normalize_provider(&raw, "paper-1.20.1-196.jar");
        assert_eq!(normalized.name, "paper");
        // `./` prefix stripped, fields trimmed.
        assert_eq!(normalized.file, "paper-1.20.1-196.jar");
        assert_eq!(normalized.provider_version, "196");
        assert_eq!(normalized.minecraft_version, "1.20.1");
        // Zero filtered out, sorted, de-duped.
        assert_eq!(normalized.jdk_versions, vec![16, 17, 21]);
    }

    #[test]
    fn a_proxy_port_comes_from_its_own_config_file() {
        // BUG-059: the port was read from server.properties, which proxies never
        // read, so every proxy was taken to listen on 25565.
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("velocity.jar"), b"").unwrap();
        fs::write(dir.path().join("server.properties"), "server-port=25570\n").unwrap();
        fs::write(
            dir.path().join("velocity.toml"),
            "bind = \"0.0.0.0:25580\"\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("config.yml"),
            "listeners:\n- host: 0.0.0.0:25581\n",
        )
        .unwrap();

        assert_eq!(default_telemetry_port(dir.path(), "velocity"), 25580);
        assert_eq!(default_telemetry_port(dir.path(), "bungeecord"), 25581);
        assert_eq!(default_telemetry_port(dir.path(), "waterfall"), 25581);
        assert_eq!(default_telemetry_port(dir.path(), "paper"), 25570);
        // Import without an mserve.json, where the jar names the provider.
        assert_eq!(default_synced_config(dir.path()).telemetry_port, 25580);

        // mserve.json without a port, then with one the user chose.
        let mut object = json!({ "provider": { "name": "bungeecord" } });
        let port = |object: &Value| {
            sanitize_mserve_value_config(dir.path(), object.as_object().unwrap()).telemetry_port
        };
        assert_eq!(port(&object), 25581);
        object["telemetry_port"] = json!(25590);
        assert_eq!(port(&object), 25590);
    }

    #[test]
    fn a_proxy_without_a_bind_uses_its_own_default_port() {
        // BUG-059
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(default_telemetry_port(dir.path(), "velocity"), 25565);
        assert_eq!(default_telemetry_port(dir.path(), "bungeecord"), 25577);
        assert_eq!(default_telemetry_port(dir.path(), "paper"), 25565);
        fs::write(dir.path().join("config.yml"), "listeners: [\n").unwrap();
        assert_eq!(default_telemetry_port(dir.path(), "waterfall"), 25577);
    }
}
