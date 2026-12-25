use super::super::reservation::new_runtime;
use super::super::stop::stop_server_with;
use super::super::test_support::config;
use super::*;
use crate::app::ServerRuntime;
use crate::app::support::{
    RunEnd, end_update_quit, exit_instead_of_updating, isolate_in_own_process_group,
    mark_stopping_for_update, refuse_while_quitting, request_force_quit, start_installing_update,
    track_run_end, try_claim_auto_backup,
};
use std::collections::HashMap;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const FAST: QuitLimits = QuitLimits {
    stop: Duration::from_secs(60),
    ask_again: Duration::from_secs(60),
    kill_settle: Duration::from_secs(10),
    poll: Duration::from_millis(20),
};

/// A "server" that reads one console line, notes it in `got.txt` and exits.
fn obedient_child(directory: &Path) -> Child {
    #[cfg(windows)]
    let mut command = Command::new("cmd");
    #[cfg(windows)]
    command.args(["/V:ON", "/C", "set /p line=& echo !line!>got.txt"]);
    #[cfg(not(windows))]
    let mut command = Command::new("sh");
    #[cfg(not(windows))]
    command.args(["-c", "read line; echo \"$line\" > got.txt"]);
    spawn(command.current_dir(directory))
}

/// A "server" that never reads its console.
fn deaf_child() -> Child {
    #[cfg(windows)]
    let mut command = Command::new("ping");
    #[cfg(windows)]
    command.args(["-n", "120", "127.0.0.1"]);
    #[cfg(not(windows))]
    let mut command = Command::new("sleep");
    #[cfg(not(windows))]
    command.arg("120");
    spawn(&mut command)
}

fn spawn(command: &mut Command) -> Child {
    command.stdin(Stdio::piped()).stdout(Stdio::null());
    isolate_in_own_process_group(command);
    command.spawn().expect("spawn a stand-in server")
}

fn record(directory: &str, state: LifecycleState) -> ServerRuntime {
    new_runtime(
        directory.to_string(),
        &server_key(directory),
        &config(None),
        "127.0.0.1".to_string(),
        25565,
        crate::app::support::next_generation(),
        state,
    )
}

fn owned(directory: &Path, mut child: Child) -> ServerRuntime {
    let mut runtime = record(&directory.to_string_lossy(), LifecycleState::Online);
    runtime.java_executable = Some("java".to_string());
    runtime.stdin = child.stdin.take().map(|stdin| Arc::new(Mutex::new(stdin)));
    runtime.pid = Some(child.id());
    runtime.child = Some(child);
    runtime
}

fn processes(runtimes: Vec<ServerRuntime>) -> Processes {
    Arc::new(Mutex::new(
        runtimes
            .into_iter()
            .map(|runtime| (server_key(&runtime.directory), runtime))
            .collect::<HashMap<_, _>>(),
    ))
}

/// What a supervisor saw of an exit.
struct Exit {
    success: bool,
    stop_requested: bool,
    force_killed: bool,
}

/// Stands in for the supervisors: removes runs whose process exited. With
/// `backup_for` set, each run end then holds that long, like an on-close backup.
struct Supervisor {
    done: Arc<AtomicBool>,
    exits: Arc<Mutex<Vec<Exit>>>,
    thread: std::thread::JoinHandle<()>,
}

impl Supervisor {
    fn start(processes: &Processes, backup_for: Duration) -> Self {
        let done = Arc::new(AtomicBool::new(false));
        let exits = Arc::new(Mutex::new(vec![]));
        let (processes, stop, seen) = (processes.clone(), done.clone(), exits.clone());
        let thread = std::thread::spawn(move || {
            let mut ending: Vec<(Instant, RunEnd)> = vec![];
            while !stop.load(Ordering::Relaxed) {
                let mut guard = processes.lock().unwrap();
                let exited = guard
                    .iter_mut()
                    .filter_map(|(key, runtime)| {
                        let status = runtime.child.as_mut()?.try_wait().ok()??;
                        Some((key.clone(), status.success()))
                    })
                    .collect::<Vec<_>>();
                for (key, success) in exited {
                    let runtime = guard.remove(&key).unwrap();
                    ending.push((
                        Instant::now(),
                        track_run_end(&processes, &runtime.directory),
                    ));
                    seen.lock().unwrap().push(Exit {
                        success,
                        stop_requested: runtime.stop_requested,
                        force_killed: runtime.force_killed,
                    });
                }
                drop(guard);
                ending.retain(|(since, _)| since.elapsed() < backup_for);
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        Self {
            done,
            exits,
            thread,
        }
    }

    fn finish(self) -> Vec<Exit> {
        self.done.store(true, Ordering::Relaxed);
        self.thread.join().unwrap();
        Arc::into_inner(self.exits).unwrap().into_inner().unwrap()
    }
}

/// Stops through the Stop button's own code.
struct FakeHost {
    processes: Processes,
    busy: Box<dyn Fn() -> Vec<String>>,
    reports: Mutex<Vec<QuitProgress>>,
    /// Press "Force quit" at this report.
    force_at: Option<usize>,
}

impl FakeHost {
    fn new(processes: &Processes) -> Self {
        Self {
            processes: processes.clone(),
            busy: Box::new(Vec::new),
            reports: Mutex::default(),
            force_at: None,
        }
    }
}

impl QuitHost for FakeHost {
    fn stop(&self, directory: &str) {
        stop_server_with(directory, &self.processes, &|_| {}).unwrap();
    }

    fn busy_servers(&self) -> Vec<String> {
        (self.busy)()
    }

    fn report(&self, progress: &QuitProgress) {
        let mut reports = self.reports.lock().unwrap();
        reports.push(progress.clone());
        if self.force_at == Some(reports.len()) {
            request_force_quit(&self.processes);
        }
    }
}

fn received(directory: &Path) -> String {
    std::fs::read_to_string(directory.join("got.txt"))
        .unwrap_or_default()
        .trim()
        .to_string()
}

#[test]
fn every_owned_server_gets_its_own_stop_command_and_saves_before_the_quit_ends() {
    let (game, proxy) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let game_runtime = owned(game.path(), obedient_child(game.path()));
    let mut proxy_runtime = owned(proxy.path(), obedient_child(proxy.path()));
    proxy_runtime.shutdown_commands = &["end"];
    // Started outside mserve: not ours to stop.
    let adopted = record("C:/servers/adopted", LifecycleState::RunningExternal);
    let mut sleeping = record("C:/servers/sleeping", LifecycleState::Sleeping);
    sleeping.java_executable = Some("java".to_string());
    let listener = Arc::new(AtomicBool::new(false));
    sleeping.sleep_stop = Some(listener.clone());
    let processes = processes(vec![game_runtime, proxy_runtime, adopted, sleeping]);
    mark_quitting(&processes);
    let supervisor = Supervisor::start(&processes, Duration::ZERO);

    let end = run_quit(&processes, &FakeHost::new(&processes), &FAST);

    let exits = supervisor.finish();
    assert_eq!(end, QuitEnd::Done);
    assert_eq!(received(game.path()), "stop");
    assert_eq!(received(proxy.path()), "end");
    assert_eq!(exits.len(), 2);
    for exit in exits {
        // A requested stop is what keeps auto-restart from bringing it back.
        assert!(exit.success && exit.stop_requested && !exit.force_killed);
    }
    // The sleeping server let go of its port; the adopted one is untouched.
    assert!(listener.load(Ordering::Relaxed));
    let guard = processes.lock().unwrap();
    assert_eq!(guard.keys().collect::<Vec<_>>(), ["c:/servers/adopted"]);
    assert_eq!(
        guard["c:/servers/adopted"].state,
        LifecycleState::RunningExternal
    );
}

#[test]
fn a_server_that_ignores_the_stop_is_killed_after_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let processes = processes(vec![owned(dir.path(), deaf_child())]);
    mark_quitting(&processes);
    let supervisor = Supervisor::start(&processes, Duration::ZERO);
    let host = FakeHost::new(&processes);
    let started = Instant::now();

    let limits = QuitLimits {
        stop: Duration::from_millis(400),
        ..FAST
    };
    let end = run_quit(&processes, &host, &limits);

    assert!(started.elapsed() >= limits.stop);
    assert_eq!(end, QuitEnd::Done);
    let exits = supervisor.finish();
    // Force killed: its world wasn't saved, so no on-close backup of it.
    assert!(!exits[0].success && exits[0].force_killed);
    let reports = host.reports.lock().unwrap();
    assert_eq!(reports[0].stopping, [dir.path().to_string_lossy()]);
}

#[test]
fn a_stop_that_got_lost_is_sent_again() {
    let dir = tempfile::tempdir().unwrap();
    // Swallows the first line, like a console that wasn't reading yet.
    #[cfg(windows)]
    let mut command = Command::new("cmd");
    #[cfg(windows)]
    command.args([
        "/V:ON",
        "/C",
        "set /p lost=& set /p line=& echo !line!>got.txt",
    ]);
    #[cfg(not(windows))]
    let mut command = Command::new("sh");
    #[cfg(not(windows))]
    command.args(["-c", "read lost; read line; echo \"$line\" > got.txt"]);
    let child = spawn(command.current_dir(dir.path()));
    let processes = processes(vec![owned(dir.path(), child)]);
    mark_quitting(&processes);
    let supervisor = Supervisor::start(&processes, Duration::ZERO);
    let limits = QuitLimits {
        ask_again: Duration::from_millis(300),
        ..FAST
    };

    let end = run_quit(&processes, &FakeHost::new(&processes), &limits);

    let exits = supervisor.finish();
    assert_eq!(end, QuitEnd::Done);
    assert!(!exits[0].force_killed);
    assert_eq!(received(dir.path()), "stop");
}

#[test]
fn force_quit_stops_waiting_and_kills_what_is_left() {
    let dir = tempfile::tempdir().unwrap();
    let processes = processes(vec![owned(dir.path(), deaf_child())]);
    mark_quitting(&processes);
    let mut host = FakeHost::new(&processes);
    host.force_at = Some(3);
    let started = Instant::now();

    assert_eq!(run_quit(&processes, &host, &FAST), QuitEnd::Forced);

    assert!(started.elapsed() < FAST.stop);
    let mut guard = processes.lock().unwrap();
    let runtime = guard.values_mut().next().unwrap();
    assert!(runtime.force_killed);
    assert!(!runtime.child.as_mut().unwrap().wait().unwrap().success());
}

#[test]
fn the_quit_waits_for_the_backup_that_follows_the_stop() {
    let dir = tempfile::tempdir().unwrap();
    let processes = processes(vec![owned(dir.path(), obedient_child(dir.path()))]);
    mark_quitting(&processes);
    let on_close = Duration::from_millis(500);
    let supervisor = Supervisor::start(&processes, on_close);
    let host = FakeHost::new(&processes);
    let started = Instant::now();

    assert_eq!(run_quit(&processes, &host, &FAST), QuitEnd::Done);

    assert!(started.elapsed() >= on_close);
    supervisor.finish();
    let reports = host.reports.lock().unwrap();
    let last = reports.last().unwrap();
    assert!(last.stopping.is_empty());
    assert_eq!(last.finishing, [dir.path().to_string_lossy()]);
}

#[test]
fn a_backup_already_running_is_waited_for_past_the_stop_limit() {
    let dir = tempfile::tempdir().unwrap();
    let directory = dir.path().to_string_lossy().into_owned();
    let claim = try_claim_auto_backup(&directory).unwrap();
    let processes = processes(vec![]);
    mark_quitting(&processes);
    let copying = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        drop(claim);
    });
    let mut host = FakeHost::new(&processes);
    let key = server_key(&directory);
    let only_this = key.clone();
    host.busy = Box::new(move || {
        let mut busy = servers_with_backup_tasks();
        busy.retain(|server| *server == only_this);
        busy
    });
    let limits = QuitLimits {
        stop: Duration::from_millis(50),
        ..FAST
    };

    assert_eq!(run_quit(&processes, &host, &limits), QuitEnd::Done);

    assert!(!servers_with_backup_tasks().contains(&key));
    assert_eq!(host.reports.lock().unwrap()[0].finishing, [key]);
    copying.join().unwrap();
}

#[test]
fn a_sleeping_server_is_released_only_after_its_on_close_backup() {
    let directory = "C:/servers/dozing";
    let mut sleeping = record(directory, LifecycleState::Sleeping);
    sleeping.java_executable = Some("java".to_string());
    let listener = Arc::new(AtomicBool::new(false));
    sleeping.sleep_stop = Some(listener.clone());
    let processes = processes(vec![sleeping]);
    mark_quitting(&processes);
    let run_end = track_run_end(&processes, directory);
    let released = listener.clone();
    let backing_up = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        assert!(!released.load(Ordering::Relaxed));
        drop(run_end);
    });

    run_quit(&processes, &FakeHost::new(&processes), &FAST);

    backing_up.join().unwrap();
    assert!(listener.load(Ordering::Relaxed));
    assert!(processes.lock().unwrap().is_empty());
}

#[test]
fn nothing_starts_once_a_quit_has_begun() {
    let quitting = processes(vec![]);
    let other = processes(vec![]);
    assert!(refuse_while_quitting(&quitting).is_ok());

    assert!(mark_quitting(&quitting));
    assert!(!mark_quitting(&quitting), "one quit at a time");

    assert!(refuse_while_quitting(&quitting).is_err());
    assert!(refuse_while_quitting(&other).is_ok());
}

#[test]
fn an_update_stops_the_servers_first_and_starts_work_again_if_it_fails() {
    let dir = tempfile::tempdir().unwrap();
    let processes = processes(vec![owned(dir.path(), obedient_child(dir.path()))]);
    let supervisor = Supervisor::start(&processes, Duration::ZERO);
    let host = FakeHost::new(&processes);
    assert!(mark_stopping_for_update(&processes));

    assert_eq!(run_quit(&processes, &host, &FAST), QuitEnd::Done);

    assert!(supervisor.finish()[0].success);
    assert!(
        host.reports
            .lock()
            .unwrap()
            .iter()
            .all(|report| report.for_update)
    );
    assert!(start_installing_update(&processes));
    assert!(refuse_while_quitting(&processes).is_err());
    assert!(end_update_quit(&processes));
    assert!(refuse_while_quitting(&processes).is_ok());
    assert!(mark_quitting(&processes), "a later quit works");
}

#[test]
fn closing_while_stopping_for_an_update_exits_instead_of_installing() {
    let processes = processes(vec![]);
    assert!(mark_stopping_for_update(&processes));
    assert!(!mark_quitting(&processes));
    exit_instead_of_updating(&processes);

    assert!(!start_installing_update(&processes));
    assert!(!end_update_quit(&processes), "a real quit is not undone");
    assert!(refuse_while_quitting(&processes).is_err());
}

#[test]
fn a_shutdown_waits_only_for_servers_that_would_lose_something() {
    let nothing = processes(vec![
        record("external", LifecycleState::RunningExternal),
        record("crashed", LifecycleState::Crashed),
    ]);
    assert!(!has_servers_to_stop(&nothing));

    let ending = track_run_end(&nothing, "crashed");
    assert!(has_servers_to_stop(&nothing), "its backup is still going");
    drop(ending);

    // A start that has claimed the server, and a parked one.
    let mut reserved = record("starting", LifecycleState::Starting);
    reserved.java_executable = Some("java".to_string());
    assert!(has_servers_to_stop(&processes(vec![reserved])));
    assert!(has_servers_to_stop(&processes(vec![record(
        "sleeping",
        LifecycleState::Sleeping
    )])));
}
