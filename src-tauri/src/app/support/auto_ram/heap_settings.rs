//! The heap flags of a launch, and how heap sizes are written.

use super::{AutoRamPlan, GC_LOG_FLAG, GC_LOG_MIN_JAVA};

/// First Java release with `-XX:G1PeriodicGCInterval` (JEP 346).
const PERIODIC_GC_MIN_JAVA: u32 = 12;
/// How often an idle G1 heap runs a GC that can uncommit memory, in ms.
const PERIODIC_GC_INTERVAL_MS: u32 = 60_000;

/// The heap flags for one start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::app) struct HeapSettings {
    pub initial_gb: f64,
    pub max_gb: f64,
    /// Add G1 periodic GC so an idle server returns memory (auto + Java 12+).
    pub periodic_uncommit: bool,
    /// Log collections to `logs/mserve-gc.log`, which the next start learns
    /// from (auto + Java 9+).
    pub gc_log: bool,
}

impl HeapSettings {
    /// Manual mode: the whole heap reserved up front.
    pub fn fixed(ram_gb: f64) -> Self {
        Self {
            initial_gb: ram_gb,
            max_gb: ram_gb,
            periodic_uncommit: false,
            gc_log: false,
        }
    }

    pub fn auto(plan: &AutoRamPlan, java_major: Option<u32>) -> Self {
        Self {
            initial_gb: plan.initial_gb,
            max_gb: plan.cap_gb,
            periodic_uncommit: java_major.is_some_and(|major| major >= PERIODIC_GC_MIN_JAVA),
            gc_log: java_major.is_some_and(|major| major >= GC_LOG_MIN_JAVA),
        }
    }

    /// JVM options, in launch order.
    pub fn jvm_args(&self) -> Vec<String> {
        let mut args = vec![
            format!("-Xmx{}", format_heap_size(self.max_gb)),
            format!("-Xms{}", format_heap_size(self.initial_gb.min(self.max_gb))),
        ];
        if self.periodic_uncommit {
            args.push("-XX:+UseG1GC".to_string());
            args.push(format!(
                "-XX:G1PeriodicGCInterval={PERIODIC_GC_INTERVAL_MS}"
            ));
        }
        if self.gc_log {
            args.push(GC_LOG_FLAG.to_string());
        }
        args
    }
}

/// Formats a heap size (in gigabytes, fractional allowed) into a JVM size token.
/// Whole gigabytes use the `G` suffix; sub-gigabyte values fall back to `M` so
/// values like 0.5 GB are emitted as `512M` (the JVM rejects fractional `G`).
pub(in crate::app) fn format_heap_size(ram_gb: f64) -> String {
    let megabytes = (ram_gb.max(0.25) * 1024.0).round() as u64;
    if megabytes.is_multiple_of(1024) {
        format!("{}G", megabytes / 1024)
    } else {
        format!("{megabytes}M")
    }
}

/// Human label for console lines, e.g. `4 GB`, `512 MB`.
pub(in crate::app) fn format_ram_label(ram_gb: f64) -> String {
    let megabytes = (ram_gb.max(0.0) * 1024.0).round() as u64;
    if megabytes.is_multiple_of(1024) {
        format!("{} GB", megabytes / 1024)
    } else {
        format!("{megabytes} MB")
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::footprint;
    use super::super::{ServerKind, plan_auto_ram};
    use super::*;

    #[test]
    fn initial_heap_is_at_most_one_gigabyte() {
        let plan = plan_auto_ram(&footprint(ServerKind::Modpack), 64.0, 0.0);
        assert_eq!(plan.cap_gb, 6.0);
        assert_eq!(plan.initial_gb, 1.0);
    }

    #[test]
    fn manual_heap_keeps_xms_equal_to_xmx() {
        assert_eq!(
            HeapSettings::fixed(4.0).jvm_args(),
            vec!["-Xmx4G", "-Xms4G"]
        );
        assert_eq!(
            HeapSettings::fixed(0.5).jvm_args(),
            vec!["-Xmx512M", "-Xms512M"]
        );
    }

    #[test]
    fn auto_heap_is_elastic_and_uncommits_on_java_12_plus() {
        let plan = plan_auto_ram(&footprint(ServerKind::Plugin), 32.0, 0.0);
        assert_eq!(
            HeapSettings::auto(&plan, Some(21)).jvm_args(),
            vec![
                "-Xmx3G",
                "-Xms768M",
                "-XX:+UseG1GC",
                "-XX:G1PeriodicGCInterval=60000",
                GC_LOG_FLAG,
            ]
        );
        // Java 11 has no periodic GC but does log; Java 8 (or unknown) gets
        // just the elastic heap.
        assert_eq!(
            HeapSettings::auto(&plan, Some(11)).jvm_args(),
            vec!["-Xmx3G", "-Xms768M", GC_LOG_FLAG]
        );
        assert_eq!(
            HeapSettings::auto(&plan, Some(8)).jvm_args(),
            vec!["-Xmx3G", "-Xms768M"]
        );
        assert_eq!(
            HeapSettings::auto(&plan, None).jvm_args(),
            vec!["-Xmx3G", "-Xms768M"]
        );
    }

    #[test]
    fn heap_labels() {
        assert_eq!(format_heap_size(0.75), "768M");
        assert_eq!(format_ram_label(2.0), "2 GB");
        assert_eq!(format_ram_label(0.5), "512 MB");
    }
}
