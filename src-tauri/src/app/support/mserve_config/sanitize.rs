//! Reads an mserve.json value into a complete config, filling in and clamping what is off.

use super::provider::sanitize_provider;
use super::{
    DEFAULT_SLEEP_IDLE_MINUTES, DEFAULT_SLEEP_MOTD, DEFAULT_STORAGE_LIMIT_GB, default_auto_backup,
    default_synced_config, find_first_jar_file_name, generate_server_id, normalize_auto_backup,
    normalize_backup_policy, normalize_backup_scope, normalize_hosting_choice,
    normalize_whitelist_join_prompt, sanitize_custom_flags, sanitize_telemetry_host,
    sanitize_telemetry_port,
};
use crate::app::SyncedMserveConfig;
use crate::app::support::{RAM_MODE_MANUAL, normalize_ram_mode};
use std::path::Path;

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
    config.hosting_choice = normalize_hosting_choice(
        object
            .get("hosting_choice")
            .and_then(|value| value.as_str()),
    );
    config.whitelist_join_prompt = normalize_whitelist_join_prompt(
        object
            .get("whitelist_join_prompt")
            .and_then(|value| value.as_str()),
    );

    config
}

#[cfg(test)]
mod tests {
    use super::super::json_file::{synced_mserve_json_value, unknown_mserve_json_entries};
    use super::super::{DEFAULT_SLEEP_IDLE_MINUTES, DEFAULT_SLEEP_MOTD, default_synced_config};
    use super::*;

    use serde_json::json;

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
    fn whitelist_join_prompt_round_trips_and_older_files_get_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let config = sanitize_mserve_value_config(dir.path(), &serde_json::Map::new());
        assert_eq!(config.whitelist_join_prompt, "until-handled");
        assert_eq!(
            default_synced_config(dir.path()).whitelist_join_prompt,
            "until-handled"
        );

        let object = json!({ "whitelist_join_prompt": "auto-hide" });
        let config = sanitize_mserve_value_config(dir.path(), object.as_object().unwrap());
        assert_eq!(config.whitelist_join_prompt, "auto-hide");
        assert_eq!(
            synced_mserve_json_value(&config)["whitelist_join_prompt"],
            json!("auto-hide")
        );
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
    fn hosting_choice_round_trips_and_older_files_have_none() {
        let dir = tempfile::tempdir().unwrap();
        // An older mserve.json (or an imported server) has no choice.
        let config = sanitize_mserve_value_config(dir.path(), &serde_json::Map::new());
        assert_eq!(config.hosting_choice, None);
        assert_eq!(
            synced_mserve_json_value(&config)["hosting_choice"],
            json!(null)
        );
        assert_eq!(default_synced_config(dir.path()).hosting_choice, None);

        let object = json!({ "hosting_choice": "tunnel" });
        let map = object.as_object().unwrap().clone();
        assert!(unknown_mserve_json_entries(&map).is_empty());
        let config = sanitize_mserve_value_config(dir.path(), &map);
        assert_eq!(config.hosting_choice.as_deref(), Some("tunnel"));
        assert_eq!(
            synced_mserve_json_value(&config)["hosting_choice"],
            json!("tunnel")
        );

        // Junk (a bad value or type) reads as no choice instead of failing.
        for junk in [json!("router"), json!(3), json!(true)] {
            let object = json!({ "hosting_choice": junk });
            let config = sanitize_mserve_value_config(dir.path(), object.as_object().unwrap());
            assert_eq!(config.hosting_choice, None);
        }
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
}
