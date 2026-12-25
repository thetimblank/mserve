//! The state events a runtime reports.

use crate::app::{LifecycleState, ServerRuntime, ServerRuntimeStateEvent};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub(in crate::app) fn state_event(runtime: &ServerRuntime) -> ServerRuntimeStateEvent {
    ServerRuntimeStateEvent {
        directory: runtime.directory.clone(),
        state: runtime.state,
        pid: runtime.pid,
        started_at: Some(runtime.started_at.to_rfc3339()),
        exit_code: runtime.exit_code,
        stderr_tail: runtime.stderr_tail.iter().cloned().collect(),
        server_port: Some(runtime.server_port),
        stop_requested: runtime.stop_requested,
    }
}

/// Removes `key` from the map only while it still holds the runtime of
/// `generation`, so a stale path can never delete a newer runtime (e.g. a start
/// that replaced a sleeping one).
pub(in crate::app) fn remove_if_current(
    processes: &Arc<Mutex<HashMap<String, ServerRuntime>>>,
    key: &str,
    generation: u64,
) -> Option<ServerRuntime> {
    let mut guard = processes.lock().ok()?;
    if guard.get(key)?.generation != generation {
        return None;
    }
    guard.remove(key)
}

/// A `server-runtime-state` event reporting `directory` as offline.
pub(in crate::app) fn offline_state_event(
    directory: String,
    server_port: u16,
) -> ServerRuntimeStateEvent {
    ServerRuntimeStateEvent {
        directory,
        state: LifecycleState::Offline,
        pid: None,
        started_at: None,
        exit_code: None,
        stderr_tail: Vec::new(),
        server_port: Some(server_port),
        stop_requested: false,
    }
}
