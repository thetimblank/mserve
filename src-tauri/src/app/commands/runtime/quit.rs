//! Quitting mserve without losing progress. Every server it owns is stopped the
//! way the Stop button does it, all at once, and mserve waits for them to save
//! and exit, and for the backups that follow. Servers still up after
//! [`STOP_LIMIT`] are force killed, and the user can force the quit at any time.
//! Servers mserve didn't start are left running.
//!
//! The window and tray side of this is in `app/window.rs`.

use super::Processes;
use super::force_kill::kill_owned_servers;
use super::reservation::is_start_reservation;
use super::stop::stop_server_blocking;
use crate::app::support::{
    is_force_quit_requested, mark_quitting, pending_run_ends, server_key, servers_being_restored,
    servers_with_backup_tasks,
};
use crate::app::{LifecycleState, RuntimeState};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use tauri::Manager;

/// How long the servers get to save and stop. Big modpacks can need a minute or
/// two, so this is only a backstop for one that hangs: nobody has to sit it out,
/// because the quit can be forced at any time.
const STOP_LIMIT: Duration = Duration::from_secs(5 * 60);
/// How long the supervisors get to see the servers a quit killed as gone.
const KILL_SETTLE: Duration = Duration::from_secs(10);
/// A server still up this long after being asked is asked again: the command can
/// get lost (a failed write, a console not reading yet).
const ASK_AGAIN: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(250);
/// A last moment before exiting for the tunnel and router forward tasks of the
/// servers that stopped to clean up after themselves.
const EXIT_SETTLE: Duration = Duration::from_millis(500);
/// A forced quit ends mserve after this even if the quit itself is stuck.
pub(in crate::app) const FORCE_BACKSTOP: Duration = Duration::from_secs(3);

struct QuitLimits {
    stop: Duration,
    ask_again: Duration,
    kill_settle: Duration,
    poll: Duration,
}

/// What a quit is still waiting for, as server directories.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct QuitProgress {
    /// Servers that haven't exited yet.
    pub(in crate::app) stopping: Vec<String>,
    /// Stopped servers with a backup, restore or cleanup still running.
    pub(in crate::app) finishing: Vec<String>,
}

#[derive(Debug, PartialEq)]
enum QuitEnd {
    Done,
    Forced,
}

/// What the quit needs from the app (a fake stands in for it in the tests).
trait QuitHost {
    /// Asks one server to stop. Must not wait for it.
    fn stop(&self, directory: &str);
    /// The servers being backed up or restored.
    fn busy_servers(&self) -> Vec<String>;
    fn report(&self, progress: &QuitProgress);
}

/// The servers to ask to stop now, all the ones still up, and the run ends still
/// being finished. `asked` holds when each run was last asked.
fn survey(
    processes: &Processes,
    asked: &mut HashMap<u64, Instant>,
    ask_again: Duration,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let Ok(mut guard) = processes.lock() else {
        return Default::default();
    };
    // Read under the lock: a run end is recorded before its entry goes.
    let run_ends = pending_run_ends(processes);
    let ending = run_ends
        .iter()
        .map(|directory| server_key(directory))
        .collect::<HashSet<_>>();
    let mut to_stop = vec![];
    let mut stopping = vec![];
    for (key, runtime) in guard.iter_mut() {
        if runtime.state == LifecycleState::Sleeping {
            // Its backup runs first: releasing it now would skip that.
            if !ending.contains(key) {
                to_stop.push(runtime.directory.clone());
                stopping.push(runtime.directory.clone());
            }
        } else if runtime.child.is_some() || is_start_reservation(runtime) {
            runtime.quit_stop = true;
            if asked
                .get(&runtime.generation)
                .is_none_or(|at| at.elapsed() >= ask_again)
            {
                asked.insert(runtime.generation, Instant::now());
                to_stop.push(runtime.directory.clone());
            }
            stopping.push(runtime.directory.clone());
        }
    }
    (to_stop, stopping, run_ends)
}

fn run_quit(processes: &Processes, host: &impl QuitHost, limits: &QuitLimits) -> QuitEnd {
    let started = Instant::now();
    let mut asked = HashMap::new();
    let mut killed_at: Option<Instant> = None;
    loop {
        if is_force_quit_requested(processes) {
            kill_owned_servers(processes);
            return QuitEnd::Forced;
        }
        let (to_stop, mut stopping, run_ends) = survey(processes, &mut asked, limits.ask_again);
        for directory in &to_stop {
            host.stop(directory);
        }
        // A killed server that still isn't gone is given up on: exiting takes
        // it with mserve (job object, process groups).
        if killed_at.is_some_and(|at| at.elapsed() >= limits.kill_settle) {
            stopping.clear();
        }
        let mut listed = stopping
            .iter()
            .map(|directory| server_key(directory))
            .collect::<HashSet<_>>();
        let finishing = run_ends
            .into_iter()
            .chain(host.busy_servers())
            .filter(|directory| listed.insert(server_key(directory)))
            .collect::<Vec<_>>();
        if stopping.is_empty() && finishing.is_empty() {
            return QuitEnd::Done;
        }
        if killed_at.is_none() && !stopping.is_empty() && started.elapsed() >= limits.stop {
            eprintln!("[Quit] Force killing servers that did not stop in time: {stopping:?}");
            kill_owned_servers(processes);
            killed_at = Some(Instant::now());
        }
        host.report(&QuitProgress {
            stopping,
            finishing,
        });
        std::thread::sleep(limits.poll);
    }
}

struct AppQuit {
    app: tauri::AppHandle,
    processes: Processes,
    /// Whether anything had to be waited for.
    waited: std::cell::Cell<bool>,
}

impl QuitHost for AppQuit {
    fn stop(&self, directory: &str) {
        // Its own thread: a server that doesn't read its console can block the
        // write, and the others must not wait for it.
        let (directory, processes, app) = (
            directory.to_string(),
            self.processes.clone(),
            self.app.clone(),
        );
        std::thread::spawn(move || {
            if let Err(err) = stop_server_blocking(&directory, &processes, &app) {
                eprintln!("[Quit] Could not stop {directory}: {err}");
            }
        });
    }

    fn busy_servers(&self) -> Vec<String> {
        let mut busy = servers_with_backup_tasks();
        busy.extend(servers_being_restored());
        busy
    }

    fn report(&self, progress: &QuitProgress) {
        self.waited.set(true);
        crate::app::window::show_quit_progress(&self.app, progress);
    }
}

/// Stops the owned servers on a background thread and then exits mserve. Does
/// nothing when a quit is already under way.
pub(in crate::app) fn begin_quit(app: &tauri::AppHandle) {
    let processes = app.state::<RuntimeState>().processes.clone();
    if !mark_quitting(&processes) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let host = AppQuit {
            app,
            processes: processes.clone(),
            waited: std::cell::Cell::new(false),
        };
        let limits = QuitLimits {
            stop: STOP_LIMIT,
            ask_again: ASK_AGAIN,
            kill_settle: KILL_SETTLE,
            poll: POLL,
        };
        let end = run_quit(&processes, &host, &limits);
        if end == QuitEnd::Forced || host.waited.get() {
            std::thread::sleep(EXIT_SETTLE);
        }
        // Not the Tauri exit: the webview's cleanup races the window's
        // destruction and logs "Failed to unregister class Chrome_WidgetWin_0".
        std::process::exit(0);
    });
}

#[cfg(test)]
mod tests;
