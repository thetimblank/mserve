//! Pending settings: what the save commands stage while a server's JVM runs,
//! and the commands that show and drop that set. The set itself lives in the
//! `.mserve-pending.json` sidecar (`support/pending_settings.rs`), and the
//! start path applies it (`apply_pending_before_launch`).

use crate::app::support::{
    PendingSettings, apply_pending_settings, discard_pending_settings_files, emit_system_line,
    is_rcon_managed, is_restoring, read_pending_settings, server_key,
};
use crate::app::{LifecycleState, Serialize, ServerRuntime};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

type Processes = Arc<Mutex<HashMap<String, ServerRuntime>>>;

/// Whether a tracked server has a JVM: its child is alive, or it is starting,
/// online, stopping or running outside mserve. Offline, crashed and sleeping
/// servers have none, so their files can be written directly.
pub(in crate::app) fn jvm_running(runtime: &mut ServerRuntime) -> bool {
    let alive = runtime
        .child
        .as_mut()
        .is_some_and(|child| matches!(child.try_wait(), Ok(None)));
    alive
        || matches!(
            runtime.state,
            LifecycleState::Starting
                | LifecycleState::Online
                | LifecycleState::Stopping
                | LifecycleState::RunningExternal
        )
}

/// What a save did: wrote the server's files, or staged the change for the
/// next start because a JVM runs.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SettingsSaveOutcome {
    pub(in crate::app) staged: bool,
}

fn emit_lines(app: Option<&tauri::AppHandle>, directory: &str, lines: Vec<String>) {
    let Some(app) = app else {
        for line in lines {
            eprintln!("[Server] {line}");
        }
        return;
    };
    for line in lines {
        emit_system_line(app, directory, line);
    }
}

/// Applies the pending set ahead of a save made while no JVM runs, so the save
/// lands on top of the changes the page showed as pending (its fields are
/// filled from them) and nothing stays pending on a stopped server.
pub(in crate::app) fn apply_pending_before_save(app: Option<&tauri::AppHandle>, directory: &str) {
    let lines = apply_pending_settings(Path::new(directory.trim())).lines();
    emit_lines(app, directory, lines);
}

/// The start path's apply: right before the config a launch reads, once no
/// JVM runs for the server (a second starter, or a run still being reaped,
/// skips it: that start fails anyway, and the next one applies).
pub(in crate::app) fn apply_pending_before_launch(
    app: &tauri::AppHandle,
    directory: &str,
    processes: &Processes,
) {
    if launch_may_apply_pending(processes, directory) {
        apply_pending_before_save(Some(app), directory);
    }
}

fn launch_may_apply_pending(processes: &Processes, directory: &str) -> bool {
    let key = server_key(directory);
    match processes.lock() {
        Ok(mut guard) => !is_restoring(&key) && !guard.get_mut(&key).is_some_and(jvm_running),
        Err(_) => false,
    }
}

/// Whether mserve manages RCON once the pending set applies.
pub(in crate::app) fn rcon_managed_after_pending(directory: &Path) -> bool {
    read_pending_settings(directory)
        .ok()
        .and_then(|pending| pending.mserve.get("rcon_enabled").and_then(Value::as_bool))
        .unwrap_or_else(|| is_rcon_managed(directory))
}

/// The pending set, with how many changes it holds.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PendingSettingsSummary {
    count: usize,
    #[serde(flatten)]
    settings: PendingSettings,
}

fn existing_directory(directory: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(directory.trim());
    if !path.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }
    Ok(path)
}

/// The changes that apply on the server's next start.
#[tauri::command]
pub(in crate::app) fn get_pending_settings(
    directory: String,
) -> Result<PendingSettingsSummary, String> {
    let settings = read_pending_settings(&existing_directory(&directory)?)?;
    Ok(PendingSettingsSummary {
        count: settings.count(),
        settings,
    })
}

/// Drops every pending change (and a staged jar) without applying it.
#[tauri::command]
pub(in crate::app) fn discard_pending_settings(directory: String) -> Result<(), String> {
    discard_pending_settings_files(&existing_directory(&directory)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::RuntimeServerConfig;
    use crate::app::commands::new_runtime;

    fn runtime(state: LifecycleState) -> ServerRuntime {
        new_runtime(
            "dir".to_string(),
            "dir",
            &RuntimeServerConfig::default(),
            "127.0.0.1".to_string(),
            25565,
            1,
            state,
        )
    }

    #[test]
    fn only_a_server_with_a_jvm_stages_its_saves() {
        for state in [
            LifecycleState::Starting,
            LifecycleState::Online,
            LifecycleState::Stopping,
            LifecycleState::RunningExternal,
        ] {
            assert!(jvm_running(&mut runtime(state)), "{state:?}");
        }
        for state in [
            LifecycleState::Offline,
            LifecycleState::Crashed,
            LifecycleState::Sleeping,
        ] {
            assert!(!jvm_running(&mut runtime(state)), "{state:?}");
        }
    }

    #[test]
    fn a_launch_applies_the_set_only_once_no_jvm_runs() {
        let processes = Processes::default();
        assert!(launch_may_apply_pending(&processes, "dir"));
        for (state, applies) in [
            // A wake from sleep, or a start over a finished run.
            (LifecycleState::Sleeping, true),
            (LifecycleState::Crashed, true),
            // A second starter, or a run not reaped yet: that start fails anyway.
            (LifecycleState::Starting, false),
            (LifecycleState::Stopping, false),
        ] {
            processes
                .lock()
                .unwrap()
                .insert("dir".to_string(), runtime(state));
            assert_eq!(
                launch_may_apply_pending(&processes, "dir"),
                applies,
                "{state:?}"
            );
        }
    }

    #[test]
    fn the_page_gets_the_set_with_its_count() {
        let dir = tempfile::tempdir().unwrap();
        let directory = dir.path().to_string_lossy().to_string();
        assert_eq!(
            serde_json::to_value(get_pending_settings(directory.clone()).unwrap()).unwrap(),
            serde_json::json!({ "count": 0 })
        );
        crate::app::support::update_pending_settings(dir.path(), |pending| {
            pending
                .mserve
                .insert("ram".to_string(), serde_json::json!(6.0));
            pending
                .properties
                .insert("motd".to_string(), "Hi".to_string());
            Ok(())
        })
        .unwrap();

        assert_eq!(
            serde_json::to_value(get_pending_settings(directory.clone()).unwrap()).unwrap(),
            serde_json::json!({ "count": 2, "mserve": { "ram": 6.0 }, "properties": { "motd": "Hi" } })
        );
        discard_pending_settings(directory.clone()).unwrap();
        assert_eq!(get_pending_settings(directory).unwrap().count, 0);
    }

    #[test]
    fn pending_rcon_off_counts_before_it_applies() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("mserve.json"), r#"{"id":"srv"}"#).unwrap();
        assert!(rcon_managed_after_pending(dir.path()));
        crate::app::support::update_pending_settings(dir.path(), |pending| {
            pending
                .mserve
                .insert("rcon_enabled".to_string(), Value::Bool(false));
            Ok(())
        })
        .unwrap();
        assert!(!rcon_managed_after_pending(dir.path()));
        assert!(is_rcon_managed(dir.path()));
    }
}
