//! Auto RAM learning: each auto start looks at how the last run used its heap
//! and moves the cap.
//!
//! An auto run logs its collections (`gc_log.rs`) and the output reader notes
//! a heap `OutOfMemoryError`. The next start reads both, before the JVM starts a
//! new log:
//! - the run ran out of heap, or kept more than 80% of its cap after GC for a
//!   whole window: raise the cap;
//! - over at least 30 minutes it never kept more than 30%: lower it, a step at
//!   a time;
//! - otherwise keep it.
//!
//! The learned cap replaces the footprint estimate (plugins or mods added since
//! move it by the same amount the estimate moves) and is still capped by what
//! the machine can spare at each start.
//!
//! Kept in a dot-prefixed sidecar, like `.mserve-start-times.json`: it is
//! mserve's bookkeeping, not a setting, so it stays out of mserve.json and the
//! synced config structs.

mod gc_log;

use super::{MAX_ESTIMATE_GB, ServerFootprint, estimate_gb, format_ram_label};
use crate::app::support::core::replace_file;
use gc_log::{GcSummary, read_gc_summary, remove_gc_logs};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub(in crate::app) use gc_log::{GC_LOG_DIR, GC_LOG_FLAG, GC_LOG_MIN_JAVA};

const RAM_LEARNING_FILE: &str = ".mserve-auto-ram.json";

/// Retained heap above this share of the cap means the server is short on heap.
const RAISE_ABOVE: f64 = 0.8;
/// Retained heap below this share of the cap means the cap is far too big.
const LOWER_BELOW: f64 = 0.3;
/// Lowering needs this many counted windows (5 min each): 30 minutes of data.
const MIN_WINDOWS_TO_LOWER: usize = 6;
/// A raise is at least this much of the old cap (an OOM: `OOM_RAISE`).
const RAISE_FACTOR: f64 = 1.25;
const OOM_RAISE_FACTOR: f64 = 1.5;
/// After a raise, the retained heap should be at most this share of the cap.
const RAISED_SHARE: f64 = 0.6;
/// A lower takes the cap to this share of the old one (a quarter off per run).
const LOWER_FACTOR: f64 = 0.75;
/// Learned caps move in half-gigabyte steps.
const STEP_GB: f64 = 0.5;

/// Serializes read-modify-writes of the sidecar (start path and output readers).
static RAM_LEARNING_LOCK: Mutex<()> = Mutex::new(());

/// The sidecar.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub(in crate::app) struct RamLearning {
    /// The cap learned from past runs, in GB. `None`: use the estimate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    learned_gb: Option<f64>,
    /// The footprint estimate when `learned_gb` was set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    learned_estimate_gb: Option<f64>,
    /// The last auto run, still to be learned from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_run: Option<AutoRun>,
}

/// One auto run, recorded at its start.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(in crate::app) struct AutoRun {
    /// The run's `-Xmx`, in GB.
    max_gb: f64,
    /// Whether the run writes a GC log (Java 9+).
    #[serde(default)]
    gc_log: bool,
    /// The server logged a heap `OutOfMemoryError`.
    #[serde(default)]
    heap_oom: bool,
}

impl AutoRun {
    pub(in crate::app) fn new(max_gb: f64, gc_log: bool) -> Self {
        Self {
            max_gb,
            gc_log,
            heap_oom: false,
        }
    }
}

impl RamLearning {
    /// The cap this server would like: the learned one, moved by however much
    /// the estimate grew since (new plugins or mods). `None` before any lesson.
    fn target_gb(&self, estimate_gb: f64) -> Option<f64> {
        let learned = self.learned_gb.filter(|gb| gb.is_finite() && *gb > 0.0)?;
        let grown = self
            .learned_estimate_gb
            .map_or(0.0, |then| (estimate_gb - then).max(0.0));
        Some((learned + grown).min(MAX_ESTIMATE_GB))
    }
}

fn learning_path(directory: &Path) -> PathBuf {
    directory.join(RAM_LEARNING_FILE)
}

fn read_learning(directory: &Path) -> RamLearning {
    fs::read_to_string(learning_path(directory))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write_learning(directory: &Path, learning: &RamLearning) {
    let result = serde_json::to_vec_pretty(learning)
        .map_err(|err| err.to_string())
        .and_then(|bytes| {
            replace_file(&learning_path(directory), &bytes).map_err(|err| err.to_string())
        });
    if let Err(err) = result {
        eprintln!("[Server] Could not save what auto memory learned: {err}");
    }
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    RAM_LEARNING_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The learned cap for a server, without learning anything new (the UI's plan).
pub(in crate::app) fn learned_target_gb(directory: &Path, estimate_gb: f64) -> Option<f64> {
    read_learning(directory).target_gb(estimate_gb)
}

/// Why a cap changed.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Reason {
    OutOfMemory,
    NearLimit { peak_gb: f64 },
    Unused { peak_gb: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Change {
    new_gb: f64,
    reason: Reason,
}

fn ceil_step(value: f64) -> f64 {
    (value / STEP_GB - 1e-9).ceil() * STEP_GB
}

fn floor_step(value: f64) -> f64 {
    (value / STEP_GB + 1e-9).floor() * STEP_GB
}

/// The decision rule. `target_gb` is the cap the server would like before this
/// lesson; the run's own cap may be lower when the machine was short. A raise
/// never goes below `target_gb` and a lower never above it, so a run the
/// machine squeezed can't undo what earlier runs taught.
fn decide(
    run: &AutoRun,
    summary: Option<&GcSummary>,
    target_gb: f64,
    minimum_gb: f64,
) -> Option<Change> {
    let max = run.max_gb;
    if !(max.is_finite() && max > 0.0) {
        return None;
    }
    let peak = summary.map(|summary| summary.peak_retained_gb);

    let change = if run.heap_oom {
        let by_peak = peak.map_or(0.0, |peak| ceil_step(peak / RAISED_SHARE));
        Change {
            new_gb: ceil_step(max * OOM_RAISE_FACTOR).max(by_peak),
            reason: Reason::OutOfMemory,
        }
    } else {
        let summary = summary?;
        let peak = summary.peak_retained_gb;
        if peak >= max * RAISE_ABOVE {
            Change {
                new_gb: ceil_step(max * RAISE_FACTOR).max(ceil_step(peak / RAISED_SHARE)),
                reason: Reason::NearLimit { peak_gb: peak },
            }
        } else if peak < max * LOWER_BELOW && summary.windows >= MIN_WINDOWS_TO_LOWER {
            Change {
                new_gb: floor_step(max * LOWER_FACTOR).max(minimum_gb),
                reason: Reason::Unused { peak_gb: peak },
            }
        } else {
            return None;
        }
    };

    let new_gb = change.new_gb.min(MAX_ESTIMATE_GB);
    let moved = match change.reason {
        Reason::OutOfMemory | Reason::NearLimit { .. } => new_gb > target_gb,
        Reason::Unused { .. } => new_gb < target_gb && new_gb < max,
    };
    moved.then_some(Change { new_gb, ..change })
}

/// A heap size the server used, to one decimal: `1.4 GB`, `600 MB`.
fn usage_label(gb: f64) -> String {
    if gb >= 1.0 {
        let tenths = (gb * 10.0).round() / 10.0;
        if tenths.fract() == 0.0 {
            format!("{tenths:.0} GB")
        } else {
            format!("{tenths:.1} GB")
        }
    } else {
        format!("{} MB", ((gb * 1024.0 / 10.0).round() * 10.0) as u64)
    }
}

/// The `system` console line explaining a change.
fn describe_change(change: &Change, run: &AutoRun) -> String {
    let limit = format_ram_label(run.max_gb);
    let new = format_ram_label(change.new_gb);
    match change.reason {
        Reason::OutOfMemory => format!(
            "Auto memory: the last run ran out of memory with {limit}, so this server can now use up to {new}."
        ),
        Reason::NearLimit { peak_gb } => format!(
            "Auto memory: the last run kept {} in use, close to its {limit} limit, so this server can now use up to {new}.",
            usage_label(peak_gb)
        ),
        Reason::Unused { peak_gb } => format!(
            "Auto memory: the last run never kept more than {} in use, well under its {limit} limit, so the limit is now {new}.",
            usage_label(peak_gb)
        ),
    }
}

/// What a start learns from the last run. Worked out before the start claims
/// the server, then saved by [`commit_lesson`] once the claim holds, so a start
/// that turns out to be refused (the server is already running) changes
/// nothing and leaves the running server's log alone.
#[derive(Debug, Default, Clone, PartialEq)]
pub(in crate::app) struct Lesson {
    /// The sidecar as read: the lesson is saved only if it is unchanged.
    seen: RamLearning,
    learned_gb: Option<f64>,
    learned_estimate_gb: Option<f64>,
    /// The cap this start should aim for (`None`: the estimate).
    target_gb: Option<f64>,
    line: Option<String>,
}

impl Lesson {
    pub(in crate::app) fn target_gb(&self) -> Option<f64> {
        self.target_gb
    }

    #[cfg(test)]
    pub(in crate::app) fn with_target(target_gb: f64) -> Self {
        Self {
            target_gb: Some(target_gb),
            ..Self::default()
        }
    }
}

/// Reads the sidecar and the last run's GC log and decides. Reads only.
pub(in crate::app) fn prepare_lesson(directory: &Path, footprint: &ServerFootprint) -> Lesson {
    let estimate = estimate_gb(footprint);
    let seen = read_learning(directory);
    let target = seen.target_gb(estimate);
    let change = seen.last_run.as_ref().and_then(|run| {
        let summary = run.gc_log.then(|| read_gc_summary(directory)).flatten();
        decide(
            run,
            summary.as_ref(),
            target.unwrap_or(estimate),
            footprint.kind.minimum_gb(),
        )
        .map(|change| (change, describe_change(&change, run)))
    });

    match change {
        Some((change, line)) => Lesson {
            seen,
            learned_gb: Some(change.new_gb),
            learned_estimate_gb: Some(estimate),
            target_gb: Some(change.new_gb),
            line: Some(line),
        },
        None => Lesson {
            learned_gb: seen.learned_gb,
            learned_estimate_gb: seen.learned_estimate_gb,
            seen,
            target_gb: target,
            line: None,
        },
    }
}

/// Saves a lesson and records the run about to start (`None` when its heap isn't
/// auto RAM's, so the next start doesn't learn from it), then clears the old GC
/// log so the JVM starts a fresh one. Returns the console line to show, if the
/// lesson changed the cap. Call it after the start has claimed the server and
/// before the JVM is spawned.
pub(in crate::app) fn commit_lesson(
    directory: &Path,
    lesson: &Lesson,
    this_run: Option<AutoRun>,
) -> Option<String> {
    let _guard = lock();
    let current = read_learning(directory);
    // Another start learned from the same run first: keep what it saved.
    let applies = current == lesson.seen;
    let next = if applies {
        RamLearning {
            learned_gb: lesson.learned_gb,
            learned_estimate_gb: lesson.learned_estimate_gb,
            last_run: this_run,
        }
    } else {
        RamLearning {
            last_run: this_run,
            ..current.clone()
        }
    };
    remove_gc_logs(directory);
    if next != current {
        write_learning(directory, &next);
    }
    if applies { lesson.line.clone() } else { None }
}

/// A manual start: forget the last auto run so its log and any OOM it saw
/// aren't learned from later. Keeps the learned cap for a switch back to auto.
pub(in crate::app) fn forget_auto_run(directory: &Path) {
    let _guard = lock();
    let mut learning = read_learning(directory);
    if learning.last_run.take().is_some() {
        remove_gc_logs(directory);
        write_learning(directory, &learning);
    }
}

/// True for an `OutOfMemoryError` about the heap. Metaspace, native thread and
/// direct buffer errors aren't fixed by a bigger `-Xmx`, so they don't count.
pub(in crate::app) fn is_heap_oom_line(line: &str) -> bool {
    line.contains("java.lang.OutOfMemoryError: Java heap space")
        || line.contains("java.lang.OutOfMemoryError: GC overhead limit exceeded")
}

/// Records that the running auto run ran out of heap. Does nothing for a
/// manual run (no recorded auto run).
pub(in crate::app) fn note_heap_oom(directory: &Path) {
    let _guard = lock();
    let mut learning = read_learning(directory);
    if let Some(run) = learning.last_run.as_mut()
        && !run.heap_oom
    {
        run.heap_oom = true;
        write_learning(directory, &learning);
    }
}

#[cfg(test)]
mod tests {
    use super::super::ServerKind;
    use super::super::test_support::footprint;
    use super::*;

    fn summary(windows: usize, peak_retained_gb: f64) -> GcSummary {
        GcSummary {
            windows,
            peak_retained_gb,
        }
    }

    fn run(max_gb: f64) -> AutoRun {
        AutoRun::new(max_gb, true)
    }

    #[test]
    fn raises_when_retained_heap_nears_the_cap() {
        // 3.4 of 4 GB (85%): max(4 × 1.25 = 5, 3.4 / 0.6 = 5.67 → 6).
        let change = decide(&run(4.0), Some(&summary(1, 3.4)), 4.0, 1.0).unwrap();
        assert_eq!(change.new_gb, 6.0);
        assert_eq!(change.reason, Reason::NearLimit { peak_gb: 3.4 });
        // Just over 80%: the plain 25% step.
        let change = decide(&run(4.0), Some(&summary(1, 3.25)), 4.0, 1.0).unwrap();
        assert_eq!(change.new_gb, 5.5);
    }

    #[test]
    fn an_out_of_memory_error_raises_without_a_gc_log() {
        let oom = AutoRun {
            heap_oom: true,
            ..AutoRun::new(3.0, false)
        };
        let change = decide(&oom, None, 3.0, 1.0).unwrap();
        assert_eq!(change.new_gb, 4.5);
        assert_eq!(change.reason, Reason::OutOfMemory);
    }

    #[test]
    fn lowers_after_half_an_hour_well_under_the_cap() {
        // 1 of 6 GB (17%) over 30 minutes: max(6 × 0.75 = 4.5, 1 / 0.5 = 2).
        let change = decide(&run(6.0), Some(&summary(6, 1.0)), 6.0, 1.0).unwrap();
        assert_eq!(change.new_gb, 4.5);
        assert_eq!(change.reason, Reason::Unused { peak_gb: 1.0 });
        // A quarter off at most, in half-gigabyte steps.
        let change = decide(&run(4.0), Some(&summary(6, 1.15)), 4.0, 1.0).unwrap();
        assert_eq!(change.new_gb, 3.0);
        // Nor below the kind minimum.
        let change = decide(&run(2.5), Some(&summary(6, 0.2)), 2.5, 2.0).unwrap();
        assert_eq!(change.new_gb, 2.0);
    }

    #[test]
    fn keeps_the_cap_in_between_or_with_too_little_data() {
        // 50%: fine.
        assert_eq!(decide(&run(4.0), Some(&summary(20, 2.0)), 4.0, 1.0), None);
        // Low, but only 25 minutes of data.
        assert_eq!(decide(&run(4.0), Some(&summary(5, 0.5)), 4.0, 1.0), None);
        // No GC log and no OOM.
        assert_eq!(decide(&run(4.0), None, 4.0, 1.0), None);
        // Already at the kind minimum.
        assert_eq!(decide(&run(1.0), Some(&summary(12, 0.1)), 1.0, 1.0), None);
    }

    #[test]
    fn a_run_the_machine_squeezed_does_not_undo_the_target() {
        // The server wanted 8 GB but the PC gave 4: high use at 4 says nothing
        // new, and the target stays.
        assert_eq!(decide(&run(4.0), Some(&summary(3, 3.5)), 8.0, 1.0), None);
        // Low use even at the squeezed cap does lower the target.
        let change = decide(&run(4.0), Some(&summary(8, 0.5)), 8.0, 1.0).unwrap();
        assert_eq!(change.new_gb, 3.0);
    }

    #[test]
    fn raises_stop_at_the_estimate_ceiling() {
        let change = decide(&run(14.0), Some(&summary(2, 13.0)), 14.0, 1.0).unwrap();
        assert_eq!(change.new_gb, MAX_ESTIMATE_GB);
        assert_eq!(decide(&run(16.0), Some(&summary(2, 15.0)), 16.0, 1.0), None);
    }

    #[test]
    fn learned_target_follows_content_added_since() {
        let learning = RamLearning {
            learned_gb: Some(5.0),
            learned_estimate_gb: Some(3.0),
            last_run: None,
        };
        assert_eq!(learning.target_gb(3.0), Some(5.0));
        // 15 plugins later the estimate is 3.5: the learned cap moves with it.
        assert_eq!(learning.target_gb(3.5), Some(5.5));
        // Removing content doesn't lower it; the next runs will.
        assert_eq!(learning.target_gb(2.0), Some(5.0));
        assert_eq!(RamLearning::default().target_gb(3.0), None);
    }

    #[test]
    fn change_lines_explain_without_em_dashes() {
        let oom = Change {
            new_gb: 4.5,
            reason: Reason::OutOfMemory,
        };
        assert_eq!(
            describe_change(&oom, &run(3.0)),
            "Auto memory: the last run ran out of memory with 3 GB, so this server can now use up to 4608 MB."
        );
        let near = Change {
            new_gb: 6.0,
            reason: Reason::NearLimit { peak_gb: 3.42 },
        };
        assert_eq!(
            describe_change(&near, &run(4.0)),
            "Auto memory: the last run kept 3.4 GB in use, close to its 4 GB limit, so this server can now use up to 6 GB."
        );
        let unused = Change {
            new_gb: 4.5,
            reason: Reason::Unused { peak_gb: 0.6 },
        };
        let line = describe_change(&unused, &run(6.0));
        assert!(line.contains("never kept more than 610 MB"), "{line}");
        for line in [describe_change(&oom, &run(3.0)), line] {
            assert!(!line.contains('\u{2014}'));
        }
    }

    fn write_gc_log(directory: &Path, retained_mb: &[u32]) {
        let logs = directory.join(GC_LOG_DIR);
        fs::create_dir_all(&logs).unwrap();
        // Two collections per 5-minute window past the 2-minute warmup.
        let text: String = retained_mb
            .iter()
            .enumerate()
            .flat_map(|(window, mb)| {
                let start = 130.0 + window as f64 * 300.0;
                [start, start + 100.0].map(|uptime| {
                    format!("[2026-12-20T10:00:00.000+0000][{uptime}s] GC(1) Pause Young (Normal) (G1 Evacuation Pause) 4000M->{mb}M(4096M) 5.0ms\n")
                })
            })
            .collect();
        fs::write(logs.join("mserve-gc.log"), text).unwrap();
    }

    #[test]
    fn a_start_learns_from_the_last_run_and_records_its_own() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let paper = footprint(ServerKind::Plugin);

        // First start: nothing to learn yet.
        let lesson = prepare_lesson(dir, &paper);
        assert_eq!(lesson.target_gb(), None);
        assert_eq!(
            commit_lesson(dir, &lesson, Some(AutoRun::new(3.0, true))),
            None
        );

        // The run kept 2.6 of 3 GB in use (87%).
        write_gc_log(dir, &[2000, 2662]);
        let lesson = prepare_lesson(dir, &paper);
        assert_eq!(lesson.target_gb(), Some(4.5));
        let line = commit_lesson(dir, &lesson, Some(AutoRun::new(4.5, true))).unwrap();
        assert!(line.contains("up to 4608 MB"), "{line}");
        // The log was consumed and the new run recorded.
        assert!(!dir.join(GC_LOG_DIR).join("mserve-gc.log").exists());
        assert_eq!(learned_target_gb(dir, 3.0), Some(4.5));

        // An OOM in the 4.5 GB run.
        note_heap_oom(dir);
        let lesson = prepare_lesson(dir, &paper);
        assert_eq!(lesson.target_gb(), Some(7.0));
        assert!(commit_lesson(dir, &lesson, Some(AutoRun::new(7.0, true))).is_some());

        // Half an hour at 1 GB of 7: down a step.
        write_gc_log(dir, &[1024; 6]);
        let lesson = prepare_lesson(dir, &paper);
        assert_eq!(lesson.target_gb(), Some(5.0));
    }

    #[test]
    fn a_stale_lesson_is_not_saved_twice() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let paper = footprint(ServerKind::Plugin);
        commit_lesson(dir, &Lesson::default(), Some(AutoRun::new(3.0, false)));
        note_heap_oom(dir);

        // Two starts read the same OOM; only the first one saves it.
        let first = prepare_lesson(dir, &paper);
        let second = prepare_lesson(dir, &paper);
        assert!(commit_lesson(dir, &first, Some(AutoRun::new(4.5, false))).is_some());
        assert_eq!(
            commit_lesson(dir, &second, Some(AutoRun::new(4.5, false))),
            None
        );
        assert_eq!(learned_target_gb(dir, 3.0), Some(4.5));
        assert_eq!(read_learning(dir).last_run, Some(AutoRun::new(4.5, false)));
    }

    #[test]
    fn a_manual_start_forgets_the_auto_run_but_keeps_the_cap() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let paper = footprint(ServerKind::Plugin);
        commit_lesson(dir, &Lesson::default(), Some(AutoRun::new(3.0, false)));
        note_heap_oom(dir);
        let lesson = prepare_lesson(dir, &paper);
        commit_lesson(dir, &lesson, Some(AutoRun::new(4.5, true)));
        write_gc_log(dir, &[4000, 4000]);

        forget_auto_run(dir);
        // An OOM in the manual run is not the auto run's.
        note_heap_oom(dir);
        assert_eq!(read_learning(dir).last_run, None);
        assert!(!dir.join(GC_LOG_DIR).join("mserve-gc.log").exists());
        let lesson = prepare_lesson(dir, &paper);
        assert_eq!(lesson.target_gb(), Some(4.5));
        assert_eq!(lesson.line, None);
    }

    #[test]
    fn a_run_with_an_overridden_heap_is_not_learned_from() {
        // (BUG-131) The last auto run still teaches; the overridden one doesn't.
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let paper = footprint(ServerKind::Plugin);
        commit_lesson(dir, &Lesson::default(), Some(AutoRun::new(3.0, true)));
        write_gc_log(dir, &[2000, 2662]);
        let lesson = prepare_lesson(dir, &paper);
        assert!(commit_lesson(dir, &lesson, None).is_some());

        // 7 GB in use is no reason to go above 4.5: that run had an 8 GB heap.
        write_gc_log(dir, &[7000; 6]);
        note_heap_oom(dir);
        let lesson = prepare_lesson(dir, &paper);
        assert_eq!(lesson.target_gb(), Some(4.5));
        assert_eq!(lesson.line, None);
    }

    #[test]
    fn a_corrupt_sidecar_reads_as_nothing_learned() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join(RAM_LEARNING_FILE), "{ nope").unwrap();
        assert_eq!(learned_target_gb(root.path(), 3.0), None);
        assert_eq!(
            prepare_lesson(root.path(), &footprint(ServerKind::Plugin)).target_gb(),
            None
        );
    }

    #[test]
    fn heap_oom_lines() {
        assert!(is_heap_oom_line(
            "[12:00:00] [Server thread/ERROR]: java.lang.OutOfMemoryError: Java heap space"
        ));
        assert!(is_heap_oom_line(
            "Exception in thread \"main\" java.lang.OutOfMemoryError: GC overhead limit exceeded"
        ));
        assert!(!is_heap_oom_line("java.lang.OutOfMemoryError: Metaspace"));
        assert!(!is_heap_oom_line(
            "java.lang.OutOfMemoryError: unable to create native thread"
        ));
    }
}
