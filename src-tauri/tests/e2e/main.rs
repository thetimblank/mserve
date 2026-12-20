//! L4 real-server end-to-end matrix (gated; never runs in the fast suite).
//!
//! Each case downloads a real provider jar, boots it with a real JVM under a tiny
//! heap, then asserts the lifecycle mserve relies on:
//!   start → port accepts (online) → Server-List-Ping reports a version →
//!   (where applicable) RCON reports TPS → graceful stop exits the process.
//!
//! These are `#[ignore]`d so `cargo test` (the fast gate) skips them. Run with:
//!   cargo test --test e2e -- --ignored            (all)
//!   cargo test --test e2e -- --ignored paper      (one)
//!
//! The cases serialize themselves through a process-wide lock (a real server can't
//! share ports/RAM/console with another), so they are safe to run under the default
//! multi-threaded harness — but `--nocapture` output stays readable regardless.
//!
//! Prerequisites (the `e2e-nightly` workflow provides these):
//!   * a JVM — `MSERVE_E2E_JAVA` (path to java[.exe]) or `JAVA_HOME`. Install a
//!     recent JDK (25+) so the newest provider jars can boot.
//!   * network access to the PaperMC / Mojang APIs.
//!   * for the modded case — `MSERVE_E2E_CUSTOM_JAR` pointing at a Fabric/Forge
//!     server jar (acquiring those needs an installer run, out of scope here).
//!
//! The seamless-wake case (`wake_relay.rs`) runs mserve's relay in front of a
//! real Paper server and joins through it.
//!
//! Graceful degradation: a case with an unmet prerequisite (no JVM, no compatible
//! release, a jar the host JVM is too old to run) prints a loud SKIP and passes —
//! *unless* `MSERVE_E2E_REQUIRE=1`, which turns every skip into a hard failure so
//! CI can't go green having booted nothing.

mod jars;
mod protocol;
mod server;

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use jars::{
    FillProject, cache_dir, download_cached, http_client, resolve_fill_jar, resolve_vanilla_jar,
    version_is_unstable,
};
use server::{
    Boot, boot_server, graceful_stop, java_executable, java_major, parse_java_major,
    wait_for_online, wait_for_tps,
};

/// Prints a loud SKIP and returns from the calling test — or panics when
/// `MSERVE_E2E_REQUIRE=1`, so a CI run that meant to boot servers can't pass by
/// skipping everything.
macro_rules! skip_or_fail {
    ($case:expr, $($arg:tt)*) => {{
        let reason = format!($($arg)*);
        if std::env::var("MSERVE_E2E_REQUIRE").is_ok() {
            panic!("[e2e:{}] REQUIRED but unmet — {}", $case, reason);
        }
        eprintln!("[e2e:{}] SKIP — {}", $case, reason);
        return;
    }};
}

/// Waits for the server to actually answer Server-List-Ping and evaluates to the
/// reported version string, turning a "host JVM too old for this jar" crash into a
/// skip rather than a red failure.
macro_rules! online_or_skip {
    ($case:expr, $server:expr) => {
        match wait_for_online(&mut $server, BOOT_TIMEOUT) {
            Boot::Ready(version) => version,
            Boot::Exited => {
                if $server.java_too_old() {
                    skip_or_fail!(
                        $case,
                        "host JVM is too old to run this jar (needs a newer Java major)"
                    );
                }
                panic!(
                    "[{}] server process exited before coming online (see log above)",
                    $case
                );
            }
            Boot::Timeout => panic!(
                "[{}] server never answered Server-List-Ping within the deadline",
                $case
            ),
        }
    };
}

// After the macros, which it uses.
mod wake_relay;

/// Process-wide serialization: real servers contend for RAM, ports, RCON and the
/// console, so exactly one case runs at a time even under multi-threaded cargo.
/// Recovers from poisoning so one panicking case doesn't wedge the rest.
static SERIAL: Mutex<()> = Mutex::new(());
pub(crate) fn serial_guard() -> std::sync::MutexGuard<'static, ()> {
    SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

const BOOT_TIMEOUT: Duration = Duration::from_secs(180);
const TPS_TIMEOUT: Duration = Duration::from_secs(90);
const STOP_TIMEOUT: Duration = Duration::from_secs(45);

/// Shared assertions for a server that should report TPS over RCON (paper/vanilla/modded).
fn assert_boots_with_tps(case: &str, jar: PathBuf, java: PathBuf, tps_commands: &[&str]) {
    let mut server = boot_server(&java, &jar, case);
    let version = online_or_skip!(case, server);
    eprintln!(
        "[e2e:{case}] online, version = {version:?} (dir: {})",
        server.dir.display()
    );

    // At least one of the provider's TPS commands should eventually yield a numeric
    // reading (RCON comes up a beat after the status listener).
    assert!(
        wait_for_tps(&mut server, tps_commands, TPS_TIMEOUT),
        "[{case}] no TPS reading from RCON {tps_commands:?}"
    );

    assert!(
        graceful_stop(&mut server, STOP_TIMEOUT),
        "[{case}] did not stop gracefully"
    );
}

#[test]
#[ignore = "real-server E2E; run with --ignored"]
fn paper_boots_online_and_reports_tps() {
    let _serial = serial_guard();
    let Some(java) = java_executable() else {
        skip_or_fail!("paper", "no JVM (set MSERVE_E2E_JAVA or JAVA_HOME)");
    };
    let client = http_client();
    let (url, name) = resolve_fill_jar(&client, "paper");
    let jar = download_cached(&client, &url, &name);
    // Paper answers the `tps` command.
    assert_boots_with_tps("paper", jar, java, &["tps"]);
}

#[test]
#[ignore = "real-server E2E; run with --ignored"]
fn vanilla_boots_online_and_reports_via_tick_query() {
    let _serial = serial_guard();
    let Some(java) = java_executable() else {
        skip_or_fail!("vanilla", "no JVM (set MSERVE_E2E_JAVA or JAVA_HOME)");
    };
    // Unknown host major → assume newest; a class-version crash then skips cleanly.
    let host_major = java_major(&java).unwrap_or(u32::MAX);
    let client = http_client();
    let Some((url, name)) = resolve_vanilla_jar(&client, host_major) else {
        skip_or_fail!(
            "vanilla",
            "no release compatible with host Java {host_major}"
        );
    };
    let jar = download_cached(&client, &url, &name);
    // Modern vanilla answers `tick query`; older has neither — try both, the
    // assertion tolerates whichever the resolved version supports.
    assert_boots_with_tps("vanilla", jar, java, &["tick query", "tps"]);
}

#[test]
#[ignore = "real-server E2E; run with --ignored"]
fn velocity_proxy_answers_slp_without_tps() {
    let _serial = serial_guard();
    let Some(java) = java_executable() else {
        skip_or_fail!("velocity", "no JVM (set MSERVE_E2E_JAVA or JAVA_HOME)");
    };
    let client = http_client();
    let (url, name) = resolve_fill_jar(&client, "velocity");
    let jar = download_cached(&client, &url, &name);

    let mut server = boot_server(&java, &jar, "velocity");
    // A proxy answers SLP (so telemetry online/version works) but exposes no TPS.
    // Reaching Ready here *is* the SLP assertion.
    let version = online_or_skip!("velocity", server);
    eprintln!(
        "[e2e:velocity] online, version = {version:?} (dir: {})",
        server.dir.display()
    );

    // Velocity is shut down via its console `end`/`shutdown`; force-kill is the
    // reliable cross-version stop here (mserve does the same after the grace).
    let _ = server.child.kill();
    assert!(server.child.wait().is_ok());
}

#[test]
#[ignore = "real-server E2E; run with --ignored"]
fn modded_custom_jar_boots_online() {
    let _serial = serial_guard();
    let Some(java) = java_executable() else {
        skip_or_fail!("modded", "no JVM (set MSERVE_E2E_JAVA or JAVA_HOME)");
    };
    let Ok(custom) = std::env::var("MSERVE_E2E_CUSTOM_JAR") else {
        // A modded jar can't be fetched unattended (installer run required), so this
        // case is *optionally* provided — an always-skip, never a REQUIRE failure.
        eprintln!("[e2e:modded] SKIP — set MSERVE_E2E_CUSTOM_JAR to a Fabric/Forge server jar.");
        return;
    };
    let jar = PathBuf::from(custom);
    assert!(
        jar.exists(),
        "[modded] MSERVE_E2E_CUSTOM_JAR does not exist: {}",
        jar.display()
    );

    let mut server = boot_server(&java, &jar, "modded");
    let version = online_or_skip!("modded", server);
    eprintln!(
        "[e2e:modded] online, version = {version:?} (dir: {})",
        server.dir.display()
    );
    let _ = graceful_stop(&mut server, STOP_TIMEOUT);
}

/// A crash (bad jar / bad flags) must surface as a non-zero exit, which the
/// supervisor maps to `crashed`. Offline but JVM-dependent, so it stays in the
/// gated matrix to keep the fast `cargo test` hermetic.
#[test]
#[ignore = "real-server E2E; run with --ignored"]
fn bogus_jar_exits_nonzero() {
    let _serial = serial_guard();
    let Some(java) = java_executable() else {
        skip_or_fail!("crash", "no JVM (set MSERVE_E2E_JAVA or JAVA_HOME)");
    };
    let dir = cache_dir().join(format!("run-crash-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bogus = dir.join("not-a-real.jar");
    std::fs::write(&bogus, b"this is not a jar").unwrap();

    let status = Command::new(java)
        .current_dir(&dir)
        .args(["-jar"])
        .arg(&bogus)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("spawn jvm");
    assert!(!status.success(), "a bogus jar should exit non-zero");
}

// Unit coverage for the resolver/parse helpers, run in the fast suite.
#[cfg(test)]
mod helper_tests {
    use super::*;

    #[test]
    fn fill_versions_keep_document_order_not_lexicographic() {
        // The exact shape that used to mis-sort: "1.10" would beat "1.8" under a
        // BTreeMap. Document order must win, so the newest family stays first.
        let json = r#"{"versions":{"1.21":["1.21.4","1.21.3"],"1.20":["1.20.6"],"1.8":["1.8.8"]}}"#;
        let project: FillProject = serde_json::from_str(json).unwrap();
        let first = project.versions.0.first().unwrap();
        assert_eq!(first.0, "1.21");
        assert_eq!(first.1[0], "1.21.4");
    }

    #[test]
    fn java_major_parses_modern_and_legacy() {
        assert_eq!(
            parse_java_major("openjdk version \"21.0.3\" 2024-04-16"),
            Some(21)
        );
        assert_eq!(parse_java_major("java version \"25\" 2025-09-16"), Some(25));
        assert_eq!(parse_java_major("java version \"1.8.0_401\""), Some(8));
        assert_eq!(parse_java_major("no version here"), None);
    }

    #[test]
    fn unstable_markers_are_filtered() {
        assert!(version_is_unstable("1.21-pre1"));
        assert!(version_is_unstable("23w31a-snapshot"));
        assert!(!version_is_unstable("1.21.4"));
    }
}
