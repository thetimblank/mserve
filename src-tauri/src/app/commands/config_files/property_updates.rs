//! Targeted server.properties updates from the security audit and the featured properties.

use crate::app::Deserialize;
use crate::app::support::{apply_properties, check_managed_property, is_rcon_managed};
use std::path::PathBuf;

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
/// are accepted. Used by the security audit's one-click hardening fixes.
#[tauri::command]
pub(in crate::app) fn apply_server_properties(
    payload: ApplyServerPropertiesPayload,
) -> Result<(), String> {
    let directory_path = PathBuf::from(payload.directory.trim());
    if !directory_path.exists() || !directory_path.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }
    if payload.updates.is_empty() {
        return Ok(());
    }

    let rcon_managed = is_rcon_managed(&directory_path);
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

    apply_properties(&directory_path, &normalized)
}

#[cfg(test)]
mod tests {
    use super::super::test_support::read_saved;
    use super::*;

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
        assert!(apply_server_properties(payload).is_err());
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

        apply_server_properties(ApplyServerPropertiesPayload {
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

        apply_server_properties(ApplyServerPropertiesPayload {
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
            apply_server_properties(ApplyServerPropertiesPayload {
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
