//! CPU and memory of a server process and its children.

use std::num::NonZeroUsize;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Default, Clone)]
pub(in crate::app) struct ProcessMetricsResult {
    pub ram_bytes: Option<u64>,
    pub ram_used: Option<f64>,
    pub cpu_used: Option<f64>,
}

fn clamp_percentage(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }

    value.clamp(0.0, 100.0)
}

/// Upper sanity bound for the RAM percent. Not a display cap: process memory
/// (RSS) includes off-heap memory, so 100-130% of `-Xmx` is normal and the real
/// value is reported. The bound only stops a bogus reading from blowing up charts.
const RAM_PERCENT_SANITY_MAX: f64 = 999.0;

fn clamp_ram_percentage(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }

    value.clamp(0.0, RAM_PERCENT_SANITY_MAX)
}

/// Process memory as a percent of the configured heap. Deliberately not capped
/// at 100: RSS counts metaspace, code cache, thread stacks, GC and direct
/// buffers on top of the heap, so a healthy server reads above 100%.
fn ram_percent_from_bytes(memory_bytes: u64, configured_ram_gb: Option<f64>) -> Option<f64> {
    let limit_gb = configured_ram_gb.filter(|value| value.is_finite() && *value > 0.0)?;
    let limit_bytes = limit_gb * (1024.0 * 1024.0 * 1024.0);
    if limit_bytes <= 0.0 {
        return None;
    }

    let percentage = (memory_bytes as f64 / limit_bytes) * 100.0;
    Some(clamp_ram_percentage(percentage))
}

// Process metrics via sysinfo (cross-platform, no shell-out). One process-wide
// `System` is shared by every supervisor: the process table is only held once
// (instead of once per running server) and CPU% stays accurate because the
// same instance persists across refreshes. Refreshes are rate-limited so
// several supervisors polling near-simultaneously reuse one snapshot instead
// of producing bogus near-zero CPU deltas.

/// Minimum spacing between full process-table refreshes.
const PROCESS_REFRESH_MIN_INTERVAL: Duration = Duration::from_millis(1000);

struct SharedSystem {
    system: System,
    last_refresh: Option<std::time::Instant>,
}

static SHARED_SYSTEM: Mutex<Option<SharedSystem>> = Mutex::new(None);

/// Converts a summed per-core CPU figure (sysinfo reports 100% per fully busy
/// core) into a share of the whole machine, 0–100.
fn machine_cpu_percent(per_core_total: f64, logical_cpus: usize) -> f64 {
    clamp_percentage(per_core_total / logical_cpus.max(1) as f64)
}

fn logical_cpu_count() -> usize {
    static COUNT: OnceLock<usize> = OnceLock::new();
    *COUNT.get_or_init(|| std::thread::available_parallelism().map_or(1, NonZeroUsize::get))
}

/// Walks parent links to decide whether `pid` is `root` or a descendant of it.
/// Capped so a malformed/cyclic parent chain can never loop forever.
fn is_in_subtree(system: &System, pid: Pid, root: Pid) -> bool {
    if pid == root {
        return true;
    }
    let mut current = pid;
    for _ in 0..64 {
        let Some(process) = system.process(current) else {
            return false;
        };
        let Some(parent) = process.parent() else {
            return false;
        };
        if parent == root {
            return true;
        }
        current = parent;
    }
    false
}

pub(in crate::app) fn collect_process_metrics(
    pid: u32,
    configured_ram_gb: Option<f64>,
) -> ProcessMetricsResult {
    let Ok(mut guard) = SHARED_SYSTEM.lock() else {
        return ProcessMetricsResult::default();
    };
    let shared = guard.get_or_insert_with(|| SharedSystem {
        system: System::new(),
        last_refresh: None,
    });

    let root = Pid::from_u32(pid);
    // Refresh every process (not just `root`) so we can sum the whole subtree.
    // Some server jars (modern bundlers/launchers) run as a small bootstrap that
    // spawns the real JVM as a child, so the heap-holding process is often a
    // descendant of the PID we spawned, not the PID itself. Summing the subtree
    // gives the true memory/CPU regardless of how the server chose to launch.
    let due = shared
        .last_refresh
        .is_none_or(|at| at.elapsed() >= PROCESS_REFRESH_MIN_INTERVAL);
    if due {
        shared.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory(),
        );
        shared.last_refresh = Some(std::time::Instant::now());
    }
    let system = &shared.system;

    if system.process(root).is_none() {
        return ProcessMetricsResult::default();
    }

    let pids: Vec<Pid> = system.processes().keys().copied().collect();
    let mut ram_bytes: u64 = 0;
    let mut cpu_total: f64 = 0.0;
    for pid in pids {
        if !is_in_subtree(system, pid, root) {
            continue;
        }
        if let Some(process) = system.process(pid) {
            ram_bytes = ram_bytes.saturating_add(process.memory());
            cpu_total += f64::from(process.cpu_usage());
        }
    }

    let cpu_used = Some(machine_cpu_percent(cpu_total, logical_cpu_count()));
    let ram_used = ram_percent_from_bytes(ram_bytes, configured_ram_gb);

    ProcessMetricsResult {
        ram_bytes: Some(ram_bytes),
        ram_used,
        cpu_used,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ram_percent_of_configured_heap() {
        // 1 GiB used of a 2 GiB heap -> 50%.
        let one_gib = 1024u64 * 1024 * 1024;
        let pct = ram_percent_from_bytes(one_gib, Some(2.0)).unwrap();
        assert!((pct - 50.0).abs() < 0.01, "got {pct}");
    }

    #[test]
    fn ram_percent_is_not_capped_at_100() {
        // Off-heap memory puts a healthy server over its -Xmx: 3412 MB of a 3 GB
        // heap reads ~111%, not 100%.
        let used = 3412u64 * 1024 * 1024;
        let pct = ram_percent_from_bytes(used, Some(3.0)).unwrap();
        assert!((pct - 111.07).abs() < 0.01, "got {pct}");
    }

    #[test]
    fn ram_percent_keeps_a_sanity_bound_and_guards_bad_limits() {
        // A bogus reading far past the heap stops at the sanity bound.
        let huge = 100u64 * 1024 * 1024 * 1024;
        assert_eq!(ram_percent_from_bytes(huge, Some(1.0)), Some(999.0));
        assert_eq!(clamp_ram_percentage(f64::NAN), 0.0);
        assert_eq!(clamp_ram_percentage(-5.0), 0.0);
        // Non-positive / missing limits yield None rather than dividing by zero.
        assert_eq!(ram_percent_from_bytes(1024, Some(0.0)), None);
        assert_eq!(ram_percent_from_bytes(1024, None), None);
    }

    #[test]
    fn cpu_is_a_share_of_the_whole_machine() {
        // Regression: 3 busy cores on an 8-core box used to clamp to 100%.
        assert!((machine_cpu_percent(300.0, 8) - 37.5).abs() < 1e-9);
        assert!((machine_cpu_percent(50.0, 1) - 50.0).abs() < 1e-9);
        // CPU stays clamped at 100 (unlike RAM).
        assert_eq!(machine_cpu_percent(900.0, 8), 100.0);
        assert_eq!(machine_cpu_percent(5000.0, 8), 100.0);
        // A zero count can't divide by zero.
        assert!((machine_cpu_percent(40.0, 0) - 40.0).abs() < 1e-9);
    }
}
