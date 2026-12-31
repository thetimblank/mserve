//! The Toybox scheduler: runs a server's announcements, schedules and
//! countdowns (`.mserve-toybox.json`, see `toybox/schedules.rs`) while it is
//! online, from the backend, so they work with the app in the background.
//!
//! The supervisor starts one scheduler thread per run once the server is
//! online (`spawn_toybox_scheduler`), like it triggers the automatic backups.
//! The thread ticks twice a second and ends with the run: as soon as the
//! server isn't online any more (stopping, crashed, asleep) or a new run took
//! over, every running countdown ends without its end action and
//! `toybox-timer-state` reports none. The saved entries stay; the next run
//! starts their clocks again (see `timing.rs` for the time rules).
//!
//! Commands go out through the shared command path (stdin when mserve started
//! the server, else its RCON session), so a scheduled `stop` is a requested
//! stop. Display lines repeated every second (boss bar, action bar) prefer the
//! RCON session, whose replies don't land in the server's console. A restart
//! goes through the Restart button's path and a backup through the automatic
//! backup path (reason `scheduled`), so auto-restart and the on-close backup
//! behave as they do for a manual restart. A random fun event's commands come
//! from `fun.rs` and a custom button's from `buttons.rs`; a button run for
//! each player reads who is online over the RCON session first.

mod buttons;
mod fun;
mod text;
mod timing;

use super::auto_backup::{AutoBackupReason, spawn_auto_backup};
use super::core::{get_runtime_config, server_key};
use super::runtime_io::{emit_system_line, write_stdin_line};
use super::{
    ToyboxButtonTarget, ToyboxTimer, query_online_player_names, read_server_toybox_schedules,
};
use crate::app::{LifecycleState, ServerRuntime};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tauri::Emitter;

pub(in crate::app) use timing::ToyboxCountdownView;
use timing::{Effect, SchedulerCore, TickInput};

pub(in crate::app) const TOYBOX_TIMER_STATE_EVENT: &str = "toybox-timer-state";

const TICK: Duration = Duration::from_millis(500);

type Processes = Arc<Mutex<HashMap<String, ServerRuntime>>>;

/// The `toybox-timer-state` payload: every countdown running on the server.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct ToyboxTimerStateEvent {
    pub directory: String,
    pub countdowns: Vec<ToyboxCountdownView>,
}

struct Entry {
    generation: u64,
    origin: Instant,
    core: SchedulerCore,
    /// The saved entries changed (`set_server_toybox_schedules`): re-read them.
    reload: bool,
    /// mserve.json's Minecraft version, for when the status ping has none.
    fallback_version: Option<String>,
}

/// The running schedulers, by server key.
static SCHEDULERS: LazyLock<Mutex<HashMap<String, Entry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
/// Boss bar slots a run left up when it ended mid-countdown (custom boss bars
/// are saved with the world), taken down when the server is next online.
static LEFT_BOSSBARS: LazyLock<Mutex<HashMap<String, Vec<u32>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn schedulers() -> std::sync::MutexGuard<'static, HashMap<String, Entry>> {
    SCHEDULERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Where the scheduler's effects go: the app, or a recorder in the tests.
trait SchedulerSink {
    fn send(&self, line: &str) -> Result<(), String>;
    fn send_quiet(&self, line: &str) -> Result<(), String>;
    /// The names of the players online (over RCON).
    fn players_online(&self) -> Result<Vec<String>, String>;
    fn restart(&self);
    fn backup(&self);
    fn note(&self, line: &str);
    fn countdowns_changed(&self, countdowns: Vec<ToyboxCountdownView>);
}

/// A display line: over the RCON session when there is one (its reply goes
/// back to mserve instead of the server's console), else the console.
fn send_display_line(processes: &Processes, key: &str, line: &str) -> Result<(), String> {
    let (rcon, stdin) = {
        let guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
        let runtime = guard
            .get(key)
            .ok_or_else(|| "Server is not running.".to_string())?;
        (runtime.rcon.clone(), runtime.stdin.clone())
    };
    if let Some(rcon) = rcon {
        return rcon.command(line).map(|_| ());
    }
    match stdin {
        Some(stdin) => write_stdin_line(&stdin, line),
        None => Err("mserve has no console or RCON connection to this server.".to_string()),
    }
}

struct AppSink {
    app: tauri::AppHandle,
    processes: Processes,
    directory: String,
    key: String,
}

impl SchedulerSink for AppSink {
    fn send(&self, line: &str) -> Result<(), String> {
        crate::app::commands::send_server_command_blocking(
            &self.directory,
            line,
            &self.processes,
            &self.app,
        )
    }

    fn send_quiet(&self, line: &str) -> Result<(), String> {
        send_display_line(&self.processes, &self.key, line)
    }

    fn players_online(&self) -> Result<Vec<String>, String> {
        let rcon = {
            let guard = self.processes.lock().map_err(|_| "Runtime lock failed.")?;
            guard
                .get(&self.key)
                .and_then(|runtime| runtime.rcon.clone())
        };
        let rcon = rcon.ok_or_else(|| {
            "it needs RCON to see who is online (Settings > Telemetry & RCON).".to_string()
        })?;
        query_online_player_names(&rcon)
    }

    fn restart(&self) {
        emit_system_line(&self.app, &self.directory, "Toybox: restarting the server.");
        if let Err(err) = crate::app::commands::restart_server_from_backend(
            &self.directory,
            &self.processes,
            &self.app,
        ) {
            emit_system_line(
                &self.app,
                &self.directory,
                format!("Toybox restart failed: {err}"),
            );
        }
    }

    fn backup(&self) {
        spawn_auto_backup(
            self.app.clone(),
            self.processes.clone(),
            self.directory.clone(),
            AutoBackupReason::Scheduled,
        );
    }

    fn note(&self, line: &str) {
        emit_system_line(&self.app, &self.directory, line);
    }

    fn countdowns_changed(&self, countdowns: Vec<ToyboxCountdownView>) {
        emit_timer_state(&self.app, &self.directory, countdowns);
    }
}

fn emit_timer_state(app: &tauri::AppHandle, directory: &str, countdowns: Vec<ToyboxCountdownView>) {
    let _ = app.emit(
        TOYBOX_TIMER_STATE_EVENT,
        ToyboxTimerStateEvent {
            directory: directory.to_string(),
            countdowns,
        },
    );
}

/// What a tick needs from the run, or `None` once it isn't online any more.
struct RunView {
    players_online: Option<u32>,
    version: Option<String>,
}

fn observe_run(processes: &Processes, key: &str, generation: u64) -> Option<RunView> {
    let guard = processes.lock().ok()?;
    let runtime = guard.get(key)?;
    let online = matches!(
        runtime.state,
        LifecycleState::Online | LifecycleState::RunningExternal
    );
    if runtime.generation != generation || !online {
        return None;
    }
    let sample = runtime.latest_sample.as_ref();
    Some(RunView {
        players_online: sample.and_then(|sample| sample.players_online),
        version: sample.and_then(|sample| sample.server_version.clone()),
    })
}

/// The wall clock and Unix time now.
fn wall_clock() -> (chrono::NaiveDateTime, i64) {
    (
        chrono::Local::now().naive_local(),
        chrono::Utc::now().timestamp_millis(),
    )
}

/// Registers the scheduler of a run that just came online.
fn register(key: &str, generation: u64, directory: &Path) {
    let config = read_server_toybox_schedules(directory).unwrap_or_default();
    let fallback_version = get_runtime_config(directory)
        .ok()
        .and_then(|config| config.provider)
        .map(|provider| provider.minecraft_version)
        .filter(|version| !version.trim().is_empty());
    schedulers().insert(
        key.to_string(),
        Entry {
            generation,
            origin: Instant::now(),
            core: SchedulerCore::new(config),
            reload: false,
            fallback_version,
        },
    );
}

/// The run ended: its countdowns end (without their end actions), and the
/// boss bars they showed are noted for the next run to take down.
fn finish(key: &str, generation: u64, sink: &dyn SchedulerSink) {
    let mut map = schedulers();
    let Some(mut entry) = map.remove(key) else {
        return;
    };
    if entry.generation != generation {
        // A newer run's scheduler: not ours to end.
        map.insert(key.to_string(), entry);
        return;
    }
    drop(map);
    let slots = entry.core.bossbar_slots();
    if !slots.is_empty()
        && let Ok(mut left) = LEFT_BOSSBARS.lock()
    {
        left.entry(key.to_string()).or_default().extend(slots);
    }
    if entry.core.end_run() {
        sink.countdowns_changed(Vec::new());
    }
}

/// One tick. False once the run is over (the thread then ends).
fn step(
    processes: &Processes,
    key: &str,
    generation: u64,
    directory: &Path,
    sink: &dyn SchedulerSink,
) -> bool {
    let Some(run) = observe_run(processes, key, generation) else {
        finish(key, generation, sink);
        return false;
    };
    let (local, unix_ms) = wall_clock();
    let effects = {
        let mut map = schedulers();
        let Some(entry) = map
            .get_mut(key)
            .filter(|entry| entry.generation == generation)
        else {
            return false;
        };
        if std::mem::take(&mut entry.reload)
            && let Ok(config) = read_server_toybox_schedules(directory)
        {
            entry.core.set_config(config);
        }
        let input = TickInput {
            mono: entry.origin.elapsed(),
            local,
            unix_ms,
            players_online: run.players_online,
            version: run.version.or_else(|| entry.fallback_version.clone()),
        };
        entry.core.tick(&input)
    };
    carry_out(effects, key, generation, sink);
    true
}

fn carry_out(effects: Vec<Effect>, key: &str, generation: u64, sink: &dyn SchedulerSink) {
    let mut changed = false;
    for effect in effects {
        match effect {
            Effect::Send(line) => {
                if let Err(err) = sink.send(&line) {
                    sink.note(&format!("Toybox could not send \"{line}\": {err}"));
                }
            }
            // Repeated every second: a miss is shown by the next one.
            Effect::SendQuiet(line) => {
                let _ = sink.send_quiet(&line);
            }
            Effect::SendForEachPlayer { button, commands } => {
                send_for_each_player(&button, &commands, sink);
            }
            Effect::Restart => sink.restart(),
            Effect::Backup => sink.backup(),
            Effect::Note(line) => sink.note(&line),
            Effect::CountdownsChanged => changed = true,
        }
    }
    if changed {
        sink.countdowns_changed(countdowns_for(key, generation));
    }
}

/// A custom button's commands for each player online now, in turn.
fn send_for_each_player(button: &str, commands: &[String], sink: &dyn SchedulerSink) {
    let names = match sink.players_online() {
        Ok(names) => names,
        Err(err) => {
            sink.note(&format!(
                "Toybox could not run \"{button}\" for each player: {err}"
            ));
            return;
        }
    };
    // No one (valid) online: nothing to run.
    let Some(lines) =
        buttons::custom_button_lines(commands, ToyboxButtonTarget::Each, None, Some(&names))
    else {
        return;
    };
    for line in lines {
        if let Err(err) = sink.send(&line) {
            sink.note(&format!("Toybox could not send \"{line}\": {err}"));
        }
    }
}

fn countdowns_for(key: &str, generation: u64) -> Vec<ToyboxCountdownView> {
    schedulers()
        .get(key)
        .filter(|entry| entry.generation == generation)
        .map(|entry| entry.core.countdowns(entry.origin.elapsed()))
        .unwrap_or_default()
}

/// Starts the scheduler of a run that just came online (the supervisor calls
/// this once per run). Boss bars a run left up are taken down first.
pub(in crate::app) fn spawn_toybox_scheduler(
    processes: Processes,
    app: tauri::AppHandle,
    key: String,
    generation: u64,
    directory: String,
) {
    std::thread::spawn(move || {
        let path = Path::new(directory.trim()).to_path_buf();
        register(&key, generation, &path);
        let sink = AppSink {
            app,
            processes: processes.clone(),
            directory,
            key: key.clone(),
        };
        let left = LEFT_BOSSBARS
            .lock()
            .ok()
            .and_then(|mut left| left.remove(&key))
            .unwrap_or_default();
        for slot in left {
            let _ = sink.send_quiet(&format!("bossbar remove {}", text::bossbar_id(slot)));
        }
        while step(&processes, &key, generation, &path, &sink) {
            std::thread::sleep(TICK);
        }
    });
}

/// The saved entries changed: the server's scheduler re-reads them at its next tick.
pub(in crate::app) fn reload_toybox_schedules(directory: &str) {
    if let Some(entry) = schedulers().get_mut(&server_key(directory)) {
        entry.reload = true;
    }
}

/// The countdowns running on the server (none while it is offline).
pub(in crate::app) fn toybox_countdowns(directory: &str) -> Vec<ToyboxCountdownView> {
    schedulers()
        .get(&server_key(directory))
        .map(|entry| entry.core.countdowns(entry.origin.elapsed()))
        .unwrap_or_default()
}

const NOT_RUNNING: &str = "Start the server to run a timer.";

/// Starts a countdown (`start_toybox_timer`); it shows within half a second.
/// Returns every running countdown, as `toybox-timer-state` reports them too.
pub(in crate::app) fn start_toybox_countdown(
    app: &tauri::AppHandle,
    directory: &str,
    timer: &ToyboxTimer,
) -> Result<Vec<ToyboxCountdownView>, String> {
    let countdowns = {
        let mut map = schedulers();
        let entry = map
            .get_mut(&server_key(directory))
            .ok_or_else(|| NOT_RUNNING.to_string())?;
        let mono = entry.origin.elapsed();
        entry
            .core
            .start_countdown(timer, true, mono, wall_clock().1)?;
        entry.core.countdowns(mono)
    };
    emit_timer_state(app, directory, countdowns.clone());
    Ok(countdowns)
}

/// Stops a countdown without its end action (`cancel_toybox_countdown`).
pub(in crate::app) fn cancel_running_countdown(
    app: &tauri::AppHandle,
    directory: &str,
    id: &str,
) -> Result<Vec<ToyboxCountdownView>, String> {
    let countdowns = {
        let mut map = schedulers();
        let entry = map
            .get_mut(&server_key(directory))
            .ok_or_else(|| "The server is not online.".to_string())?;
        if !entry.core.cancel_countdown(id) {
            return Err("That countdown has already ended.".to_string());
        }
        entry.core.countdowns(entry.origin.elapsed())
    };
    emit_timer_state(app, directory, countdowns.clone());
    Ok(countdowns)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::RconConfig;
    use crate::app::commands::new_runtime;
    use crate::app::support::testkit::{FakeMinecraftServer, FakeServerConfig};
    use crate::app::support::{RconSession, ToyboxScheduledAction, ToyboxTimerDisplay};
    use crate::app::{RuntimeServerConfig, TelemetrySample};
    use std::cell::RefCell;

    #[derive(Default)]
    struct Recorder {
        /// Who `players_online` reports; `None` fails like a server without RCON.
        online: Option<Vec<String>>,
        notes: RefCell<Vec<String>>,
        sent: RefCell<Vec<String>>,
        quiet: RefCell<Vec<String>>,
        restarts: RefCell<usize>,
        changes: RefCell<Vec<Vec<ToyboxCountdownView>>>,
    }

    impl SchedulerSink for Recorder {
        fn send(&self, line: &str) -> Result<(), String> {
            self.sent.borrow_mut().push(line.to_string());
            Ok(())
        }
        fn send_quiet(&self, line: &str) -> Result<(), String> {
            self.quiet.borrow_mut().push(line.to_string());
            Ok(())
        }
        fn players_online(&self) -> Result<Vec<String>, String> {
            self.online.clone().ok_or_else(|| "no RCON".to_string())
        }
        fn restart(&self) {
            *self.restarts.borrow_mut() += 1;
        }
        fn backup(&self) {}
        fn note(&self, line: &str) {
            self.notes.borrow_mut().push(line.to_string());
        }
        fn countdowns_changed(&self, countdowns: Vec<ToyboxCountdownView>) {
            self.changes.borrow_mut().push(countdowns);
        }
    }

    fn online(directory: &Path, generation: u64, players: Option<u32>) -> (Processes, String) {
        let directory = directory.to_string_lossy().to_string();
        let key = server_key(&directory);
        let mut runtime = new_runtime(
            directory,
            &key,
            &RuntimeServerConfig::default(),
            "127.0.0.1".to_string(),
            25565,
            generation,
            LifecycleState::Online,
        );
        runtime.latest_sample = Some(TelemetrySample {
            players_online: players,
            server_version: Some("1.21.4".to_string()),
            ..TelemetrySample::default()
        });
        (
            Arc::new(Mutex::new(HashMap::from([(key.clone(), runtime)]))),
            key,
        )
    }

    fn timer() -> ToyboxTimer {
        ToyboxTimer {
            id: "t1".to_string(),
            name: "Event".to_string(),
            seconds: 60,
            display: ToyboxTimerDisplay::Bossbar,
            color: "gold".to_string(),
            end: ToyboxScheduledAction::Restart { warning_minutes: 0 },
        }
    }

    fn start(key: &str, generation: u64) {
        let mut map = schedulers();
        let entry = map
            .get_mut(key)
            .filter(|entry| entry.generation == generation)
            .unwrap();
        let mono = entry.origin.elapsed();
        entry.core.start_countdown(&timer(), true, mono, 0).unwrap();
    }

    #[test]
    fn a_stop_ends_the_running_countdowns_without_their_end_action() {
        let dir = tempfile::tempdir().unwrap();
        let (processes, key) = online(dir.path(), 41, Some(2));
        register(&key, 41, dir.path());
        start(&key, 41);
        let sink = Recorder::default();

        assert!(step(&processes, &key, 41, dir.path(), &sink));
        assert!(
            sink.quiet
                .borrow()
                .iter()
                .any(|line| line.starts_with("bossbar add "))
        );
        assert_eq!(toybox_countdowns(&key).len(), 1);

        processes.lock().unwrap().get_mut(&key).unwrap().state = LifecycleState::Stopping;
        assert!(!step(&processes, &key, 41, dir.path(), &sink));

        assert!(toybox_countdowns(&key).is_empty());
        assert_eq!(*sink.restarts.borrow(), 0);
        assert_eq!(sink.changes.borrow().last(), Some(&Vec::new()));
        // Its boss bar is noted for the next run to take down.
        assert_eq!(LEFT_BOSSBARS.lock().unwrap().remove(&key), Some(vec![1]));
    }

    #[test]
    fn a_new_run_takes_over_and_the_old_scheduler_leaves_it_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (processes, key) = online(dir.path(), 51, None);
        register(&key, 51, dir.path());
        // A restart: generation 52 is online now.
        processes.lock().unwrap().get_mut(&key).unwrap().generation = 52;
        register(&key, 52, dir.path());
        start(&key, 52);
        let sink = Recorder::default();

        assert!(!step(&processes, &key, 51, dir.path(), &sink));
        assert_eq!(toybox_countdowns(&key).len(), 1);
        assert!(sink.changes.borrow().is_empty());
        schedulers().remove(&key);
    }

    #[test]
    fn saved_announcements_run_after_a_reload() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("mserve.json"), r#"{"id":"srv"}"#).unwrap();
        let (processes, key) = online(dir.path(), 61, Some(1));
        register(&key, 61, dir.path());
        crate::app::support::update_server_toybox_schedules(
            dir.path(),
            crate::app::support::ServerToyboxSchedulesPatch {
                schedules: Some(vec![crate::app::support::ToyboxSchedule {
                    id: "s1".to_string(),
                    enabled: true,
                    when: crate::app::support::ToyboxScheduleWhen::Interval { every_minutes: 1 },
                    action: ToyboxScheduledAction::Command {
                        command: "save-all".to_string(),
                    },
                    only_when_players_online: false,
                }]),
                ..Default::default()
            },
        )
        .unwrap();
        reload_toybox_schedules(&key);
        let sink = Recorder::default();
        assert!(step(&processes, &key, 61, dir.path(), &sink));
        // Its clock starts now: a minute from now it runs.
        schedulers().get_mut(&key).unwrap().origin -= Duration::from_secs(61);
        assert!(step(&processes, &key, 61, dir.path(), &sink));
        assert_eq!(*sink.sent.borrow(), vec!["save-all".to_string()]);
        schedulers().remove(&key);
    }

    #[test]
    fn display_lines_go_over_the_rcon_session_of_the_run() {
        let server = FakeMinecraftServer::start(FakeServerConfig::default());
        let dir = tempfile::tempdir().unwrap();
        let (processes, key) = online(dir.path(), 71, Some(1));
        processes.lock().unwrap().get_mut(&key).unwrap().rcon = Some(RconSession::new(
            "127.0.0.1",
            RconConfig {
                port: server.rcon_port.unwrap(),
                password: "secret".to_string(),
            },
        ));

        send_display_line(
            &processes,
            &key,
            "bossbar set mserve:toybox_countdown_1 value 9",
        )
        .unwrap();
        send_display_line(
            &processes,
            &key,
            "bossbar set mserve:toybox_countdown_1 value 8",
        )
        .unwrap();

        assert_eq!(
            *server.rcon_commands.lock().unwrap(),
            vec![
                "bossbar set mserve:toybox_countdown_1 value 9".to_string(),
                "bossbar set mserve:toybox_countdown_1 value 8".to_string(),
            ]
        );
        // One connection for the run, not one per line.
        assert_eq!(server.rcon_connection_count(), 1);
    }

    #[test]
    fn a_button_for_each_player_runs_its_commands_for_everyone_online_in_turn() {
        let sink = Recorder {
            online: Some(vec!["Alex".to_string(), "Steve".to_string()]),
            ..Recorder::default()
        };
        carry_out(
            vec![Effect::SendForEachPlayer {
                button: "Cake".to_string(),
                commands: vec!["give {player} cake".to_string(), "/say yum".to_string()],
            }],
            "no-scheduler",
            0,
            &sink,
        );
        assert_eq!(
            *sink.sent.borrow(),
            vec!["give Alex cake", "say yum", "give Steve cake", "say yum"]
        );

        // Without RCON the list can't be read: nothing is sent, and the console says why.
        let sink = Recorder::default();
        carry_out(
            vec![Effect::SendForEachPlayer {
                button: "Cake".to_string(),
                commands: vec!["give {player} cake".to_string()],
            }],
            "no-scheduler",
            0,
            &sink,
        );
        assert!(sink.sent.borrow().is_empty());
        assert!(sink.notes.borrow()[0].contains("\"Cake\" for each player"));
    }

    #[test]
    fn a_display_line_needs_a_way_to_reach_the_server() {
        let dir = tempfile::tempdir().unwrap();
        let (processes, key) = online(dir.path(), 81, Some(1));
        assert!(send_display_line(&processes, &key, "say hi").is_err());
        assert!(send_display_line(&Processes::default(), &key, "say hi").is_err());
    }
}
