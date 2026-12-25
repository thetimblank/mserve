//! Automatic backups (mserve.json `auto_backup`: `on_start`, `on_close`,
//! `interval`). The supervisor triggers them, so they run whether or not the
//! server's page (or the app window) is open, the same as backend auto-restart.
//! Each finished attempt emits `server-backups-changed` so the UI can rescan.

use super::backups::{ensure_not_proxy, is_restoring, snapshot_then_retain};
use super::core::{get_runtime_config, server_key};
use super::runtime_io::emit_system_line;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use tauri::Emitter;

pub(in crate::app) const BACKUPS_CHANGED_EVENT: &str = "server-backups-changed";

/// The default interval, matching `default_synced_config` in `mserve_config.rs`.
const DEFAULT_INTERVAL_MINUTES: u32 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum AutoBackupReason {
    OnStart,
    OnClose,
    Interval,
    /// A Toybox schedule or countdown's backup: always on (the user asked for it).
    Scheduled,
}

impl AutoBackupReason {
    /// The mserve.json mode name, also stored as the backup's `reason`.
    fn mode(self) -> &'static str {
        match self {
            Self::OnStart => "on_start",
            Self::OnClose => "on_close",
            Self::Interval => "interval",
            Self::Scheduled => "scheduled",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::OnStart => "on start",
            Self::OnClose => "on close",
            Self::Interval => "interval",
            Self::Scheduled => "Toybox",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ServerBackupsChangedEvent {
    directory: String,
    reason: String,
    deleted_backups_count: usize,
    error: Option<String>,
}

/// The auto-backup settings in effect. Read from mserve.json at each trigger,
/// so edits made while the server runs apply to the next one.
#[derive(Debug, PartialEq)]
pub(in crate::app) struct AutoBackupSettings {
    modes: Vec<String>,
    interval: Duration,
}

impl AutoBackupSettings {
    fn from_config(modes: Option<Vec<String>>, interval_minutes: Option<u32>) -> Self {
        let minutes = interval_minutes.unwrap_or(DEFAULT_INTERVAL_MINUTES).max(1);
        Self {
            modes: modes.unwrap_or_default(),
            interval: Duration::from_secs(u64::from(minutes) * 60),
        }
    }

    /// No modes enabled when mserve.json can't be read.
    pub(in crate::app) fn load(directory: &str) -> Self {
        match get_runtime_config(&PathBuf::from(directory.trim())) {
            Ok(config) => Self::from_config(config.auto_backup, config.auto_backup_interval),
            Err(_) => Self::from_config(None, None),
        }
    }

    pub(in crate::app) fn enabled(&self, reason: AutoBackupReason) -> bool {
        reason == AutoBackupReason::Scheduled || self.modes.iter().any(|mode| mode == reason.mode())
    }

    pub(in crate::app) fn interval(&self) -> Duration {
        self.interval
    }
}

/// Server keys with their backup slot taken, by a running backup (automatic or
/// manual), a delete, or retention being applied. A slow backup and the next
/// trigger never copy the same server at once, starts wait for the slot, and
/// restores are refused.
static IN_FLIGHT: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Server keys of the backups waiting for a taken slot.
static WAITING: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// How often waiters re-check [`IN_FLIGHT`].
const IN_FLIGHT_POLL: Duration = Duration::from_millis(250);
/// The longest a start waits for its server's backup slot.
const START_WAIT_LIMIT: Duration = Duration::from_secs(15 * 60);

struct InFlight(String);

impl InFlight {
    fn claim(key: String) -> Option<Self> {
        let mut in_flight = IN_FLIGHT.lock().ok()?;
        if in_flight.contains(&key) {
            return None;
        }
        in_flight.push(key.clone());
        Some(Self(key))
    }

    /// Waits until the server's backup slot is free, then claims it.
    fn claim_after_running(key: String) -> Option<Self> {
        if let Some(claim) = Self::claim(key.clone()) {
            return Some(claim);
        }
        WAITING.lock().ok()?.push(key.clone());
        let claim = loop {
            std::thread::sleep(IN_FLIGHT_POLL);
            if let Some(claim) = Self::claim(key.clone()) {
                break Some(claim);
            }
            if IN_FLIGHT.lock().is_err() {
                break None;
            }
        };
        // Only now that the slot is taken, so a quit never sees neither.
        if let Ok(mut waiting) = WAITING.lock()
            && let Some(index) = waiting.iter().position(|waiter| *waiter == key)
        {
            waiting.swap_remove(index);
        }
        claim
    }
}

/// True while the server with this key is being backed up, or its backups are
/// being deleted or trimmed.
pub(in crate::app) fn is_backup_slot_taken(key: &str) -> bool {
    IN_FLIGHT
        .lock()
        .is_ok_and(|in_flight| in_flight.iter().any(|running| running == key))
}

/// The keys of the servers with a backup task running or queued.
pub(in crate::app) fn servers_with_backup_tasks() -> Vec<String> {
    // The waiting ones first: one that claims in between shows up in the second.
    let mut keys = WAITING
        .lock()
        .map(|waiting| waiting.clone())
        .unwrap_or_default();
    if let Ok(in_flight) = IN_FLIGHT.lock() {
        keys.extend(in_flight.iter().cloned());
    }
    keys
}

/// Blocks a start until the server's backup slot is free, so a new JVM never
/// writes the world while it's being copied (a restart, a wake, or a start
/// clicked right after a stop).
pub(in crate::app) fn wait_for_auto_backup(
    app: &tauri::AppHandle,
    directory: &str,
) -> Result<(), String> {
    let key = server_key(directory);
    if !is_backup_slot_taken(&key) {
        return Ok(());
    }
    emit_system_line(
        app,
        directory,
        "Waiting for a backup task to finish before starting...",
    );
    let started = std::time::Instant::now();
    while is_backup_slot_taken(&key) {
        if started.elapsed() >= START_WAIT_LIMIT {
            return Err(
                "A backup task for this server is still running. Try again when it's done."
                    .to_string(),
            );
        }
        std::thread::sleep(IN_FLIGHT_POLL);
    }
    Ok(())
}

impl Drop for InFlight {
    fn drop(&mut self) {
        if let Ok(mut in_flight) = IN_FLIGHT.lock() {
            in_flight.retain(|key| key != &self.0);
        }
    }
}

/// The claim on a server's backup slot, taken before a backup runs or existing
/// backups are removed. While it's held, starts wait and restores are refused.
pub(in crate::app) struct AutoBackupClaim(InFlight);

/// Claims the backup slot without waiting. The supervisor takes this for the
/// on-close backup before it announces the exit, so no start can slip in
/// between the process exiting and the backup beginning.
pub(in crate::app) fn try_claim_auto_backup(directory: &str) -> Option<AutoBackupClaim> {
    InFlight::claim(server_key(directory)).map(AutoBackupClaim)
}

/// Takes an automatic backup if `reason` is enabled for the server (a
/// `Scheduled` one always is). Blocking. Skips proxies (no worlds) and servers
/// being restored. If the server's backup slot is taken, on-start, on-close and
/// scheduled backups wait for it (they get only one trigger) and an interval
/// backup is skipped. `claim` is one already
/// taken with [`try_claim_auto_backup`].
pub(in crate::app) fn run_auto_backup(
    app: &tauri::AppHandle,
    directory: &str,
    reason: AutoBackupReason,
    claim: Option<AutoBackupClaim>,
) {
    let key = server_key(directory);
    let claim = match claim {
        Some(AutoBackupClaim(claim)) => Some(claim),
        None if reason == AutoBackupReason::Interval => InFlight::claim(key.clone()),
        None => InFlight::claim_after_running(key.clone()),
    };
    let Some(_claim) = claim else {
        return;
    };
    if !AutoBackupSettings::load(directory).enabled(reason) {
        return;
    }
    let path = PathBuf::from(directory.trim());
    if ensure_not_proxy(&path).is_err() || is_restoring(&key) {
        return;
    }

    let (deleted_backups_count, error) = match snapshot_then_retain(&path, None, reason.mode(), &[])
    {
        Ok((_, deleted)) => {
            emit_system_line(
                app,
                directory,
                format!("Auto backup created ({}).", reason.label()),
            );
            (deleted, None)
        }
        Err(err) => {
            emit_system_line(app, directory, format!("Auto backup failed: {err}"));
            (0, Some(err))
        }
    };
    let _ = app.emit(
        BACKUPS_CHANGED_EVENT,
        ServerBackupsChangedEvent {
            directory: directory.to_string(),
            reason: reason.mode().to_string(),
            deleted_backups_count,
            error,
        },
    );
}

/// [`run_auto_backup`] on its own thread, for triggers that fire while the
/// server is running (the supervisor must keep polling).
pub(in crate::app) fn spawn_auto_backup(
    app: tauri::AppHandle,
    directory: String,
    reason: AutoBackupReason,
) {
    std::thread::spawn(move || run_auto_backup(&app, &directory, reason, None));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_enable_only_the_listed_modes() {
        let settings = AutoBackupSettings::from_config(
            Some(vec!["on_close".to_string(), "interval".to_string()]),
            Some(30),
        );
        assert!(settings.enabled(AutoBackupReason::OnClose));
        assert!(settings.enabled(AutoBackupReason::Interval));
        assert!(!settings.enabled(AutoBackupReason::OnStart));
        assert_eq!(settings.interval(), Duration::from_secs(30 * 60));
    }

    #[test]
    fn settings_default_to_nothing_enabled_and_a_floor_of_one_minute() {
        let missing = AutoBackupSettings::from_config(None, None);
        assert!(!missing.enabled(AutoBackupReason::OnStart));
        assert_eq!(missing.interval(), Duration::from_secs(120 * 60));
        let zero = AutoBackupSettings::from_config(None, Some(0));
        assert_eq!(zero.interval(), Duration::from_secs(60));
    }

    #[test]
    fn in_flight_claims_are_exclusive_per_server_until_dropped() {
        let first = InFlight::claim("test-auto-backup-key".to_string());
        assert!(first.is_some());
        assert!(InFlight::claim("test-auto-backup-key".to_string()).is_none());
        drop(first);
        assert!(InFlight::claim("test-auto-backup-key".to_string()).is_some());
    }

    #[test]
    fn a_queued_backup_counts_as_a_backup_task() {
        let key = "c:/servers/queued-backup".to_string();
        let listed = || {
            servers_with_backup_tasks()
                .iter()
                .filter(|server| **server == key)
                .count()
        };
        let running = InFlight::claim(key.clone()).unwrap();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let queued = std::thread::spawn({
            let key = key.clone();
            move || {
                let _claim = InFlight::claim_after_running(key);
                released.recv().unwrap();
            }
        });
        while listed() < 2 {
            std::thread::yield_now();
        }

        // The running one ends before the queued one has looked again.
        drop(running);
        assert!(listed() >= 1);

        release.send(()).unwrap();
        queued.join().unwrap();
        assert_eq!(listed(), 0);
    }
}
