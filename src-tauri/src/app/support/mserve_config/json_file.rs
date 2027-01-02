//! Writing, patching and repairing the mserve.json file.

use super::{PORT_ASSUMED_KEY, find_first_jar_file_name};
use crate::app::SyncedMserveConfig;
use crate::app::support::{copy_jar_to_server_directory, replace_file};
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, de};
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Serializes every mserve.json write in this process, so two writes can never
/// interleave on disk. It does not make a caller's earlier read part of the
/// critical section: a whole-file writer that read mserve.json before a
/// concurrent `patch_mserve_json` can still overwrite the patched fields.
static MSERVE_JSON_WRITE_LOCK: Mutex<()> = Mutex::new(());

/// A port saved with another value is someone's choice (BUG-084).
fn forget_assumed_port(object: &mut Map<String, Value>) {
    if let Some(assumed) = object.get_mut(PORT_ASSUMED_KEY) {
        *assumed = Value::Bool(false);
    }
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
    let old_port = object.get("telemetry_port").cloned();
    for (key, update) in updates {
        object.insert((*key).to_string(), update.clone());
    }
    if object.get("telemetry_port") != old_port.as_ref() {
        forget_assumed_port(object);
    }
    let out = serde_json::to_vec_pretty(&value).map_err(|err| err.to_string())?;
    replace_file(&directory.join("mserve.json"), &out).map_err(|err| err.to_string())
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
        "hosting_choice": config.hosting_choice,
        "whitelist_join_prompt": config.whitelist_join_prompt,
    })
}

/// Every top-level key this version of mserve reads and writes.
const MSERVE_JSON_KEYS: [&str; 28] = [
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
    "hosting_choice",
    "whitelist_join_prompt",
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
        .map(|object| {
            let mut unknown = unknown_mserve_json_entries(&object);
            if object.get("telemetry_port") != Some(&serde_json::json!(config.telemetry_port)) {
                forget_assumed_port(&mut unknown);
            }
            unknown
        })
        .unwrap_or_default();
    let bytes = serde_json::to_vec_pretty(&mserve_json_value_with_unknown(config, &unknown))
        .map_err(|err| err.to_string())?;
    replace_file(&directory.join("mserve.json"), &bytes).map_err(|err| err.to_string())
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
    use super::super::sanitize::sanitize_mserve_value_config;
    use super::*;

    use serde_json::json;
    #[test]
    fn patch_mserve_json_sets_only_the_given_fields() {
        let dir = std::env::temp_dir().join(format!("mserve-patch-json-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("mserve.json"),
            r#"{"id":"abc","telemetry_port":25565,"tunnel_enabled":false}"#,
        )
        .unwrap();

        patch_mserve_json(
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
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn repair_file_errors_when_the_jar_cannot_be_copied() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("elsewhere").join("paper.jar");
        assert!(resolve_repair_file(dir.path(), &missing.to_string_lossy()).is_err());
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
}
