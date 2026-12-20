//! The GC log an auto RAM run writes (`-Xlog:gc`, Java 9+), and what it says
//! about how much heap the server really keeps.
//!
//! Each collection logs one line with the heap before and after it, such as
//! `[…][125.456s] GC(12) Pause Young (Normal) (G1 Evacuation Pause) 1024M->312M(2048M) 12.345ms`
//! (ZGC writes `1234M(15%)->456M(6%)`). The heap left after a GC is what the
//! server still holds. Its low point over a few minutes is the retained heap:
//! the world, players and plugins, without the garbage between collections.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Where the log goes, relative to the server directory (the JVM's working
/// directory). The JVM won't start if it can't open the file, so the start path
/// makes sure `logs/` exists.
pub(in crate::app) const GC_LOG_DIR: &str = "logs";
const GC_LOG_NAME: &str = "mserve-gc.log";
/// The JVM option. Two 2 MB files hold the last few hours of a busy server,
/// and the JVM rotates them itself (`mserve-gc.log.0`, `.1`).
pub(in crate::app) const GC_LOG_FLAG: &str =
    "-Xlog:gc:file=logs/mserve-gc.log:time,uptime:filecount=2,filesize=2M";
/// First Java release with unified logging (`-Xlog`).
pub(in crate::app) const GC_LOG_MIN_JAVA: u32 = 9;

/// Startup loads the world and plugins, with heap use that doesn't last.
const WARMUP_SECS: f64 = 120.0;
/// Retained heap is the lowest post-GC heap of each window of this length.
const WINDOW_SECS: f64 = 300.0;
/// A window with fewer collections says too little to count.
const MIN_SAMPLES_PER_WINDOW: u32 = 2;
/// Never read more than this from one file (the JVM keeps them at 2 MB).
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct GcSample {
    pub uptime_secs: f64,
    pub heap_after_mb: f64,
}

/// What a run's GC log says.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct GcSummary {
    /// Windows with enough collections to count (each is `WINDOW_SECS` long).
    pub windows: usize,
    /// The highest retained heap of any window: the most the server held for
    /// a whole window, in GB.
    pub peak_retained_gb: f64,
}

/// One GC log line, or `None` for anything that isn't a heap transition with
/// an uptime.
pub(super) fn parse_gc_line(line: &str) -> Option<GcSample> {
    let (uptime_secs, rest) = split_decorations(line)?;
    if !rest.contains("GC(") {
        return None;
    }
    let (_, after) = rest.split_once("->")?;
    let heap_after_mb = parse_size_mb(after)?;
    Some(GcSample {
        uptime_secs,
        heap_after_mb,
    })
}

/// Splits the leading `[…]` decorations off a line and returns the uptime one
/// (`[125.456s]`) with the rest of the line.
fn split_decorations(line: &str) -> Option<(f64, &str)> {
    let mut rest = line.trim_start();
    let mut uptime = None;
    while let Some(inner) = rest.strip_prefix('[') {
        let (decoration, tail) = inner.split_once(']')?;
        if let Some(secs) = decoration
            .strip_suffix('s')
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|secs| secs.is_finite() && *secs >= 0.0)
        {
            uptime = Some(secs);
        }
        rest = tail;
    }
    Some((uptime?, rest))
}

/// A heap size at the start of `text` (`312M(2048M) …`, `1G`, `456M(6%)`), in MB.
fn parse_size_mb(text: &str) -> Option<f64> {
    let digits = text
        .find(|ch: char| !ch.is_ascii_digit() && ch != '.')
        .unwrap_or(text.len());
    let value: f64 = text[..digits].parse().ok()?;
    let mut rest = text[digits..].chars();
    let scale = match rest.next()? {
        'B' => 1.0 / (1024.0 * 1024.0),
        'K' => 1.0 / 1024.0,
        'M' => 1.0,
        'G' => 1024.0,
        'T' => 1024.0 * 1024.0,
        _ => return None,
    };
    // The unit ends the token: `12.3ms` (a pause time) is not a heap size.
    match rest.next() {
        None | Some('(') => {}
        Some(ch) if ch.is_whitespace() => {}
        Some(_) => return None,
    }
    Some(value * scale)
}

/// The retained heap per window, past the warmup.
pub(super) fn summarize(samples: impl IntoIterator<Item = GcSample>) -> Option<GcSummary> {
    // Window index → (lowest post-GC heap, collections).
    let mut windows: BTreeMap<u64, (f64, u32)> = BTreeMap::new();
    for sample in samples {
        if sample.uptime_secs < WARMUP_SECS {
            continue;
        }
        let index = ((sample.uptime_secs - WARMUP_SECS) / WINDOW_SECS) as u64;
        let entry = windows.entry(index).or_insert((f64::INFINITY, 0));
        entry.0 = entry.0.min(sample.heap_after_mb);
        entry.1 += 1;
    }
    let retained: Vec<f64> = windows
        .values()
        .filter(|(_, count)| *count >= MIN_SAMPLES_PER_WINDOW)
        .map(|(lowest, _)| *lowest)
        .collect();
    let peak_mb = retained.iter().copied().reduce(f64::max)?;
    Some(GcSummary {
        windows: retained.len(),
        peak_retained_gb: peak_mb / 1024.0,
    })
}

/// The GC log files in the server directory: the current one and the ones
/// the JVM rotated out.
fn gc_log_files(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(directory.join(GC_LOG_DIR)) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(GC_LOG_NAME))
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect()
}

/// Reads the last run's GC log. `None` when there is none or it has too little
/// in it (a run shorter than the warmup and one window).
pub(super) fn read_gc_summary(directory: &Path) -> Option<GcSummary> {
    let mut samples = Vec::new();
    for path in gc_log_files(directory) {
        let mut bytes = Vec::new();
        let read = fs::File::open(&path)
            .and_then(|file| file.take(MAX_FILE_BYTES).read_to_end(&mut bytes));
        if read.is_err() {
            continue;
        }
        samples.extend(
            String::from_utf8_lossy(&bytes)
                .lines()
                .filter_map(parse_gc_line),
        );
    }
    summarize(samples)
}

/// Deletes the GC log once it has been learned from, so the next run starts a
/// fresh one and no run is counted twice. Best-effort.
pub(super) fn remove_gc_logs(directory: &Path) {
    for path in gc_log_files(directory) {
        if let Err(err) = fs::remove_file(&path) {
            eprintln!(
                "[Server] Could not remove the GC log {}: {err}",
                path.display()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(uptime_secs: f64, heap_after_mb: f64) -> GcSample {
        GcSample {
            uptime_secs,
            heap_after_mb,
        }
    }

    #[test]
    fn parses_g1_lines() {
        let line = "[2026-12-20T10:15:02.123+0100][125.456s] GC(12) Pause Young (Normal) (G1 Evacuation Pause) 1024M->312M(2048M) 12.345ms";
        assert_eq!(parse_gc_line(line), Some(sample(125.456, 312.0)));
        let full = "[2026-12-20T10:15:02.123+0100][9.000s] GC(3) Pause Full (System.gc()) 2G->1G(4G) 210.1ms";
        assert_eq!(parse_gc_line(full), Some(sample(9.0, 1024.0)));
        let kilobytes = "[2026-12-20T10:15:02.123+0100][1.5s] GC(0) Pause Young (Normal) (G1 Evacuation Pause) 24576K->2048K(262144K) 3.1ms";
        assert_eq!(parse_gc_line(kilobytes), Some(sample(1.5, 2.0)));
    }

    #[test]
    fn parses_zgc_and_shenandoah_lines() {
        let zgc = "[2026-12-20T10:15:02.123+0100][300.0s] GC(4) Major Collection (Warmup) 1234M(15%)->456M(6%) 0.123s";
        assert_eq!(parse_gc_line(zgc), Some(sample(300.0, 456.0)));
        let shenandoah = "[2026-12-20T10:15:02.123+0100][61.2s] GC(7) Concurrent cleanup 900M->300M(1024M) 0.154ms";
        assert_eq!(parse_gc_line(shenandoah), Some(sample(61.2, 300.0)));
    }

    #[test]
    fn skips_lines_without_a_heap_transition_or_uptime() {
        for line in [
            "[2026-12-20T10:15:02.123+0100][0.010s] Using G1",
            "[2026-12-20T10:15:02.123+0100][130.5s] GC(13) Concurrent Mark Cycle 45.678ms",
            "GC(12) Pause Young (Normal) 1024M->312M(2048M) 12.345ms",
            "[2026-12-20T10:15:02.123+0100] GC(12) Pause Young (Normal) 1024M->312M(2048M) 12.345ms",
            "[2026-12-20T10:15:02.123+0100][5.0s] GC(1) Pause Young 10M->12.3ms",
            "",
        ] {
            assert_eq!(parse_gc_line(line), None, "{line}");
        }
    }

    #[test]
    fn summary_takes_the_low_point_of_each_window_past_the_warmup() {
        let samples = [
            // Warmup: ignored even though it is the highest.
            sample(30.0, 3000.0),
            sample(100.0, 2900.0),
            // Window 0 (120–420 s): retained 1000 MB.
            sample(150.0, 1800.0),
            sample(300.0, 1000.0),
            sample(400.0, 1500.0),
            // Window 1 (420–720 s): retained 1536 MB.
            sample(450.0, 2000.0),
            sample(700.0, 1536.0),
            // Window 2: one collection only, not enough to count.
            sample(800.0, 200.0),
        ];
        let summary = summarize(samples).unwrap();
        assert_eq!(summary.windows, 2);
        assert!((summary.peak_retained_gb - 1.5).abs() < 1e-9);
    }

    #[test]
    fn summary_needs_a_counted_window() {
        assert_eq!(summarize([]), None);
        assert_eq!(summarize([sample(10.0, 500.0), sample(60.0, 400.0)]), None);
        assert_eq!(summarize([sample(200.0, 500.0)]), None);
    }

    #[test]
    fn reads_and_removes_every_rotated_file() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let logs = dir.join(GC_LOG_DIR);
        fs::create_dir_all(&logs).unwrap();
        let line = |uptime: f64, after: u32| {
            format!(
                "[2026-12-20T10:15:02.123+0100][{uptime}s] GC(1) Pause Young (Normal) (G1 Evacuation Pause) 3000M->{after}M(4096M) 5.0ms\n"
            )
        };
        fs::write(
            logs.join("mserve-gc.log.0"),
            line(130.0, 2048) + &line(200.0, 2600),
        )
        .unwrap();
        fs::write(
            logs.join("mserve-gc.log"),
            line(500.0, 900) + &line(600.0, 1000),
        )
        .unwrap();
        fs::write(logs.join("latest.log"), line(500.0, 4000)).unwrap();

        let summary = read_gc_summary(dir).unwrap();
        assert_eq!(summary.windows, 2);
        assert!((summary.peak_retained_gb - 2.0).abs() < 1e-9);

        remove_gc_logs(dir);
        assert!(gc_log_files(dir).is_empty());
        assert!(logs.join("latest.log").is_file());
        assert_eq!(read_gc_summary(dir), None);
    }

    #[test]
    fn the_flag_writes_where_the_reader_looks() {
        assert!(GC_LOG_FLAG.contains(&format!("file={GC_LOG_DIR}/{GC_LOG_NAME}:")));
    }
}
