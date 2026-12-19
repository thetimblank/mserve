//! Targeted server.properties updates from the security audit and the featured properties.

use super::{Processes, PropertiesSave, lock_properties_save, read_current_properties};
use crate::app::commands::{
    SettingsSaveOutcome, apply_pending_before_save, rcon_managed_after_pending, run_blocking,
};
use crate::app::support::{
    apply_properties, check_managed_property, update_pending_settings, user_view_of_properties,
};
use crate::app::{Deserialize, RuntimeState};
use std::path::PathBuf;
use tauri::State;

/// Keys the security audit / featured-property editor is allowed to write via
/// `apply_server_properties`. Restricting the set keeps this targeted command
/// from becoming a general-purpose arbitrary-key writer. `broadcast-rcon-to-ops`
/// is mserve-managed: only the value mserve sets (`false`) is accepted.
const APPLY_ALLOWED_KEYS: [&str; 18] = [
    "online-mode",
    "white-list",
    "enforce-whitelist",
    "enforce-secure-profile",
    "rate-limit",
    "prevent-proxy-connections",
    "spawn-protection",
    "network-compression-threshold",
    "broadcast-rcon-to-ops",
    "hide-online-players",
    "max-players",
    "view-distance",
    "simulation-distance",
    "difficulty",
    "gamemode",
    "motd",
    "pvp",
    "allow-flight",
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PropertyUpdate {
    pub(super) key: String,
    pub(super) value: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApplyServerPropertiesPayload {
    pub(super) directory: String,
    pub(super) updates: Vec<PropertyUpdate>,
}

/// Idempotently applies a set of `server.properties` key/value pairs, preserving
/// comments and ordering (unlike a whole-file rewrite). Only allow-listed keys
/// are accepted. Used by the security audit's one-click hardening fixes, the
/// featured properties and the Server list message. While the server's JVM
/// runs they are staged for its next start instead.
#[tauri::command]
pub(in crate::app) async fn apply_server_properties(
    payload: ApplyServerPropertiesPayload,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<SettingsSaveOutcome, String> {
    let processes = state.processes.clone();
    run_blocking(move || apply_server_properties_blocking(payload, &processes, Some(&app))).await
}

pub(super) fn apply_server_properties_blocking(
    payload: ApplyServerPropertiesPayload,
    processes: &Processes,
    app: Option<&tauri::AppHandle>,
) -> Result<SettingsSaveOutcome, String> {
    let directory_path = PathBuf::from(payload.directory.trim());
    if !directory_path.exists() || !directory_path.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }
    if payload.updates.is_empty() {
        return Ok(SettingsSaveOutcome { staged: false });
    }

    let rcon_managed = rcon_managed_after_pending(&directory_path);
    let mut normalized: Vec<(&'static str, String)> = Vec::with_capacity(payload.updates.len());
    for update in &payload.updates {
        let key = update.key.trim().to_lowercase();
        if rcon_managed {
            check_managed_property(&key, &update.value)?;
        }
        let allowed = APPLY_ALLOWED_KEYS
            .iter()
            .copied()
            .find(|candidate| *candidate == key)
            .ok_or_else(|| format!("Property '{}' cannot be changed here.", update.key))?;
        normalized.push((allowed, update.value.trim().to_string()));
    }

    match lock_properties_save(&payload.directory, processes)? {
        PropertiesSave::Stage => {
            // Compared with the user's values, not a relayed run's rewrite.
            let current = user_view_of_properties(
                &directory_path,
                &read_current_properties(&directory_path.join(super::SERVER_PROPERTIES_FILE_NAME))?,
            );
            let updates: Vec<(String, String)> = normalized
                .into_iter()
                .map(|(key, value)| (key.to_string(), value))
                .collect();
            update_pending_settings(&directory_path, |pending| {
                pending.stage_properties(&current, &updates);
                Ok(())
            })?;
            Ok(SettingsSaveOutcome { staged: true })
        }
        PropertiesSave::Write(_guard) => {
            apply_pending_before_save(app, &payload.directory);
            apply_properties(&directory_path, &normalized)?;
            Ok(SettingsSaveOutcome { staged: false })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::read_saved;
    use super::*;

    fn apply_server_properties_blocking_for_test(
        payload: ApplyServerPropertiesPayload,
    ) -> Result<SettingsSaveOutcome, String> {
        apply_server_properties_blocking(payload, &Processes::default(), None)
    }

    #[test]
    fn apply_rejects_keys_outside_the_allowlist() {
        let dir = tempfile::tempdir().unwrap();
        let payload = ApplyServerPropertiesPayload {
            directory: dir.path().to_string_lossy().to_string(),
            updates: vec![PropertyUpdate {
                key: "rcon.password".to_string(),
                value: "hunter2".to_string(),
            }],
        };
        assert!(apply_server_properties_blocking_for_test(payload).is_err());
    }

    #[test]
    fn apply_preserves_comments_and_other_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.properties");
        std::fs::write(
            &path,
            "# a comment\nmotd=Hello\nonline-mode=false\nlevel-name=world\n",
        )
        .unwrap();

        apply_server_properties_blocking_for_test(ApplyServerPropertiesPayload {
            directory: dir.path().to_string_lossy().to_string(),
            updates: vec![
                PropertyUpdate {
                    key: "online-mode".to_string(),
                    value: "true".to_string(),
                },
                PropertyUpdate {
                    key: "white-list".to_string(),
                    value: "true".to_string(),
                },
            ],
        })
        .unwrap();

        let result = std::fs::read_to_string(&path).unwrap();
        assert!(result.contains("# a comment"));
        assert!(result.contains("online-mode=true"));
        assert!(result.contains("level-name=world"));
        assert!(result.contains("white-list=true"));
        // The pre-existing motd line is untouched.
        assert!(result.contains("motd=Hello"));
    }

    #[test]
    fn apply_edits_a_latin1_file_without_touching_other_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.properties");
        // ISO-8859-1 bytes (0xE9 = e-acute) are not valid UTF-8.
        std::fs::write(&path, b"level-name=Caf\xe9\nonline-mode=false\n").unwrap();

        apply_server_properties_blocking_for_test(ApplyServerPropertiesPayload {
            directory: dir.path().to_string_lossy().to_string(),
            updates: vec![PropertyUpdate {
                key: "online-mode".to_string(),
                value: "true".to_string(),
            }],
        })
        .unwrap();

        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"level-name=Caf\xe9\nonline-mode=true\n"
        );
    }

    #[test]
    fn apply_refuses_rcon_values_mserve_would_revert_on_start() {
        let dir = tempfile::tempdir().unwrap();
        let apply = |key: &str, value: &str| {
            apply_server_properties_blocking_for_test(ApplyServerPropertiesPayload {
                directory: dir.path().to_string_lossy().to_string(),
                updates: vec![PropertyUpdate {
                    key: key.to_string(),
                    value: value.to_string(),
                }],
            })
        };

        for (key, value) in [("enable-rcon", "false"), ("broadcast-rcon-to-ops", "true")] {
            let err = apply(key, value).unwrap_err();
            assert!(err.contains("mserve manages RCON"), "{err}");
        }
        assert!(!dir.path().join("server.properties").exists());

        // The security audit's fix sets the value mserve provisions anyway.
        apply("broadcast-rcon-to-ops", "false").unwrap();
        assert_eq!(
            read_saved(dir.path(), "server.properties"),
            "broadcast-rcon-to-ops=false\n"
        );
    }
}
