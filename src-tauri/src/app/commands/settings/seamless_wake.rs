//! The Seamless wake setting (mserve.json `seamless_wake`, see
//! `support/wake_relay.rs`).

use super::{jvm_running, managed_server_directory};
use crate::app::RuntimeState;
use crate::app::commands::{SettingsSaveOutcome, apply_pending_before_save};
use crate::app::support::{
    emit_system_line, get_runtime_config, patch_mserve_json, read_pending_settings,
    restore_leftover_server_files, server_key, update_pending_settings,
};
use serde_json::{Map, Value, json};
use std::path::Path;
use tauri::State;

const KEY: &str = "seamless_wake";

/// Whether seamless wake is on once the pending set applies.
fn seamless_wake_after_pending(directory: &Path) -> bool {
    read_pending_settings(directory)
        .ok()
        .and_then(|pending| pending.mserve.get(KEY).and_then(Value::as_bool))
        .unwrap_or_else(|| get_runtime_config(directory).is_ok_and(|config| config.seamless_wake))
}

/// Turns seamless wake on or off. It takes effect at the next start: while a
/// JVM runs the change is staged (the run keeps how it started). Turned off on
/// a stopped server, it also puts back port settings a relayed run mserve
/// never saw end left behind.
#[tauri::command]
pub(in crate::app) fn set_server_seamless_wake(
    directory: String,
    enabled: bool,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<SettingsSaveOutcome, String> {
    let directory_path = managed_server_directory(&directory)?;
    let key = server_key(&directory);
    let running = {
        let mut processes = state.processes.lock().map_err(|_| "Runtime lock failed.")?;
        processes.get_mut(&key).is_some_and(jvm_running)
    };
    if running {
        let saved = get_runtime_config(&directory_path)?.seamless_wake;
        let mut saved_values = Map::new();
        saved_values.insert(KEY.to_string(), json!(saved));
        update_pending_settings(&directory_path, |pending| {
            pending.stage_mserve(&saved_values, [(KEY.to_string(), json!(enabled))]);
            Ok(())
        })?;
        return Ok(SettingsSaveOutcome { staged: true });
    }

    apply_pending_before_save(Some(&app), &directory);
    patch_mserve_json(&directory_path, &[(KEY, json!(enabled))])?;
    if !enabled
        && let Err(err) = restore_leftover_server_files(&state.processes, &key, &directory_path)
    {
        emit_system_line(
            &app,
            &directory,
            format!("Could not put back the port settings seamless wake changed. {err}"),
        );
    }
    Ok(SettingsSaveOutcome { staged: false })
}

/// Whether seamless wake is on for a server, counting a change pending for the
/// next start.
#[tauri::command]
pub(in crate::app) fn get_server_seamless_wake(directory: String) -> Result<bool, String> {
    Ok(seamless_wake_after_pending(Path::new(directory.trim())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pending_change_counts_before_the_saved_value() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("mserve.json"),
            r#"{"id":"srv","file":"server.jar"}"#,
        )
        .unwrap();
        assert!(!seamless_wake_after_pending(dir.path()));
        patch_mserve_json(dir.path(), &[(KEY, json!(true))]).unwrap();
        assert!(seamless_wake_after_pending(dir.path()));

        let saved = Map::from_iter([(KEY.to_string(), json!(true))]);
        update_pending_settings(dir.path(), |pending| {
            pending.stage_mserve(&saved, [(KEY.to_string(), json!(false))]);
            Ok(())
        })
        .unwrap();
        assert!(!seamless_wake_after_pending(dir.path()));
    }
}
