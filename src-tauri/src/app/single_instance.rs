//! One mserve per user session: two would work on the same servers and files
//! without seeing each other's claims (the backup slot, a download, a start).
//!
//! One named object of the OS does it: an event on Windows, an abstract socket on
//! Linux. Having it makes this the running mserve, and a later launch signals it
//! there to show its window, then ends. The OS frees it however mserve ends, so
//! nothing stale can keep it from starting. macOS opens an app once by itself.
//!
//! Not `tauri-plugin-single-instance`: the version for the Tauri used here lets two
//! launches at the same moment both start, and one next to an administrator's.

#[cfg(target_os = "linux")]
#[path = "single_instance/linux.rs"]
mod platform;
#[cfg(windows)]
#[path = "single_instance/win.rs"]
mod platform;

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    pub(super) struct Lock;

    impl Lock {
        pub(super) fn wait_for_launch(&self) {
            loop {
                std::thread::park();
            }
        }
    }

    pub(super) fn claim(_: &str) -> Option<Lock> {
        Some(Lock)
    }

    pub(super) fn signal_running(_: &str) {}
}

use std::time::{Duration, Instant};

/// How long a launch waits for an mserve that is just ending, like the one that
/// restarts into an update, which starts the new one before it exits.
const ENDING: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(100);

/// Makes this the running mserve, or ends it when there is one already. Call it
/// before anything touches the app data.
pub(super) fn claim_or_exit(identifier: &str) -> Instance {
    if let Some(instance) = claim(identifier, ENDING) {
        return instance;
    }
    // The dev build shares the installed mserve's data, so it ends here too.
    if cfg!(debug_assertions) {
        eprintln!("MSERVE is already running. Quit it first to run the dev version.");
    }
    std::process::exit(0);
}

/// Held for as long as mserve runs.
pub(super) struct Instance(platform::Lock);

impl Instance {
    /// Calls `show` on a thread of its own for every later launch, the ones since
    /// the claim included.
    pub(super) fn on_later_launch(self, show: impl Fn() + Send + 'static) {
        std::thread::spawn(move || {
            loop {
                self.0.wait_for_launch();
                show();
            }
        });
    }
}

fn claim(identifier: &str, ending: Duration) -> Option<Instance> {
    let started = Instant::now();
    let mut signaled = false;
    loop {
        if let Some(lock) = platform::claim(identifier) {
            return Some(Instance(lock));
        }
        if !signaled {
            platform::signal_running(identifier);
            signaled = true;
        }
        if started.elapsed() >= ending {
            return None;
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn identifier(test: &str) -> String {
        format!("com.mserve.test.{test}.{}", std::process::id())
    }

    fn launches(instance: Instance) -> mpsc::Receiver<()> {
        let (tell, launches) = mpsc::channel();
        instance.on_later_launch(move || {
            let _ = tell.send(());
        });
        launches
    }

    #[test]
    fn a_second_launch_is_turned_away_and_shows_the_first() {
        let identifier = identifier("second");
        let launches = launches(claim(&identifier, Duration::ZERO).unwrap());
        for _ in 0..2 {
            assert!(claim(&identifier, Duration::ZERO).is_none());
            launches.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        // Once per launch.
        assert!(launches.recv_timeout(Duration::from_millis(200)).is_err());
    }

    #[test]
    fn a_launch_while_the_first_is_still_starting_is_not_lost() {
        let identifier = identifier("starting");
        let first = claim(&identifier, Duration::ZERO).unwrap();
        assert!(claim(&identifier, Duration::ZERO).is_none());
        launches(first)
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
    }

    #[test]
    fn of_launches_at_the_same_moment_one_starts() {
        let identifier = identifier("together");
        let claims = (0..8)
            .map(|_| {
                let identifier = identifier.clone();
                std::thread::spawn(move || claim(&identifier, Duration::from_millis(300)))
            })
            .collect::<Vec<_>>();
        // All kept until the end, as a running mserve would.
        let claims = claims
            .into_iter()
            .map(|claim| claim.join().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(claims.iter().flatten().count(), 1);
    }

    #[test]
    fn a_launch_takes_over_from_an_mserve_that_is_ending() {
        let identifier = identifier("ending");
        let first = claim(&identifier, Duration::ZERO).unwrap();
        let ending = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(first);
        });
        assert!(claim(&identifier, Duration::from_secs(10)).is_some());
        ending.join().unwrap();
    }
}
