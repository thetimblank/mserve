//! How long a server takes to start, learned from its recent runs: the time from
//! spawning the JVM to the port answering (`starting` → `online`). The sleep
//! listener's wake kick uses it to tell a joining player when to rejoin.
//!
//! Kept in a dot-prefixed sidecar next to `mserve.json`, like `.mserve-content.json`:
//! it is mserve's own bookkeeping, not a setting, so it stays out of the synced
//! config structs, and it moves with the server directory.

use super::core::replace_file;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const START_TIMES_FILE: &str = ".mserve-start-times.json";
/// How many recent starts the estimate averages.
const KEPT_STARTS: usize = 5;
/// The estimate before a server has been started (and seen online) once.
pub(in crate::app) const DEFAULT_START_ESTIMATE_SECS: u32 = 30;
/// The estimate is rounded up to a multiple of this, so it reads as "about".
const ESTIMATE_STEP_SECS: u32 = 5;

/// Serializes read-modify-writes of the sidecar.
static START_TIMES_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Default, Serialize, Deserialize)]
struct StartTimes {
    /// Spawn → online of the most recent starts, oldest first, in milliseconds.
    #[serde(default)]
    recent_start_ms: Vec<u64>,
}

fn start_times_path(directory: &Path) -> PathBuf {
    directory.join(START_TIMES_FILE)
}

fn read_start_times(directory: &Path) -> StartTimes {
    fs::read_to_string(start_times_path(directory))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Records one start that reached online after `duration`. Best-effort: a failed
/// write only leaves the estimate where it was.
pub(in crate::app) fn record_start_duration(directory: &Path, duration: Duration) {
    let _guard = START_TIMES_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut times = read_start_times(directory);
    let millis = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
    times.recent_start_ms.push(millis);
    let excess = times.recent_start_ms.len().saturating_sub(KEPT_STARTS);
    times.recent_start_ms.drain(..excess);

    let result = serde_json::to_vec_pretty(&times)
        .map_err(|err| err.to_string())
        .and_then(|bytes| {
            replace_file(&start_times_path(directory), &bytes).map_err(|err| err.to_string())
        });
    if let Err(err) = result {
        eprintln!("[Server] Could not record the start time: {err}");
    }
}

/// About how many seconds this server takes to start: the average of its last
/// starts, rounded up to 5 s, or 30 s with no history yet.
pub(in crate::app) fn estimated_start_secs(directory: &Path) -> u32 {
    estimate_from(&read_start_times(directory).recent_start_ms)
}

fn estimate_from(recent_start_ms: &[u64]) -> u32 {
    let recent = &recent_start_ms[recent_start_ms.len().saturating_sub(KEPT_STARTS)..];
    if recent.is_empty() {
        return DEFAULT_START_ESTIMATE_SECS;
    }
    let total_ms: u128 = recent.iter().map(|&ms| u128::from(ms)).sum();
    let average_ms = total_ms / recent.len() as u128;
    let step_ms = u128::from(ESTIMATE_STEP_SECS) * 1000;
    let steps = average_ms.div_ceil(step_ms).max(1);
    u32::try_from(steps * u128::from(ESTIMATE_STEP_SECS)).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_history_estimates_thirty_seconds() {
        assert_eq!(estimate_from(&[]), 30);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(estimated_start_secs(dir.path()), 30);
    }

    #[test]
    fn the_estimate_rounds_up_to_five_seconds() {
        assert_eq!(estimate_from(&[12_000]), 15);
        assert_eq!(estimate_from(&[15_000]), 15);
        assert_eq!(estimate_from(&[15_001]), 20);
        // Never "about 0 seconds".
        assert_eq!(estimate_from(&[0]), 5);
        assert_eq!(estimate_from(&[400]), 5);
    }

    #[test]
    fn the_estimate_averages_the_last_five_starts() {
        // (10 + 20 + 30 + 40 + 50) / 5 = 30.
        assert_eq!(estimate_from(&[10_000, 20_000, 30_000, 40_000, 50_000]), 30);
        // Only the five most recent count: the 600 s outlier is ignored.
        assert_eq!(
            estimate_from(&[600_000, 10_000, 20_000, 30_000, 40_000, 50_000]),
            30
        );
        // Average 21.2 s rounds up to 25.
        assert_eq!(estimate_from(&[18_000, 22_000, 20_000, 24_000, 22_000]), 25);
    }

    #[test]
    fn recorded_starts_keep_only_the_last_five() {
        let dir = tempfile::tempdir().unwrap();
        record_start_duration(dir.path(), Duration::from_secs(300));
        assert_eq!(estimated_start_secs(dir.path()), 300);
        for secs in [10, 20, 30, 40, 50] {
            record_start_duration(dir.path(), Duration::from_secs(secs));
        }
        assert_eq!(read_start_times(dir.path()).recent_start_ms.len(), 5);
        assert_eq!(estimated_start_secs(dir.path()), 30);
        assert!(dir.path().join(".mserve-start-times.json").is_file());
    }

    #[test]
    fn a_corrupt_sidecar_falls_back_to_the_default() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(START_TIMES_FILE), "not json").unwrap();
        assert_eq!(estimated_start_secs(dir.path()), 30);
        // The next start replaces it.
        record_start_duration(dir.path(), Duration::from_secs(8));
        assert_eq!(estimated_start_secs(dir.path()), 10);
    }
}
