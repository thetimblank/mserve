//! The runtime entry a start reserves, and what may replace an existing one.

use super::start::default_sleep_motd;
use super::{Processes, provider_is_proxy, resolve_server_id, shutdown_commands_for};
use crate::app::support::{
    ALL_INTERFACES, WakeRelay, infer_provider_version, is_backup_slot_taken, is_restoring,
    offline_state_event, refuse_while_quitting, remove_if_current, wait_for_listener_exit,
};
use crate::app::{LifecycleState, RuntimeServerConfig, ServerRuntime, TpsCommandState};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::Emitter;
use tokio_util::sync::CancellationToken;

/// A runtime record for `config` with no process attached: the start path
/// reserves the key with one of these and fills the child in once it spawned;
/// adoption keeps it process-less.
pub(in crate::app) fn new_runtime(
    directory: String,
    key: &str,
    config: &RuntimeServerConfig,
    host: String,
    server_port: u16,
    generation: u64,
    state: LifecycleState,
) -> ServerRuntime {
    ServerRuntime {
        directory,
        child: None,
        stdin: None,
        pid: None,
        started_at: chrono::Utc::now(),
        state,
        exit_code: None,
        stderr_tail: VecDeque::new(),
        rcon: None,
        host,
        listen_ip: ALL_INTERFACES,
        server_port,
        is_proxy: provider_is_proxy(config),
        shutdown_commands: shutdown_commands_for(config),
        server_id: resolve_server_id(config, key),
        configured_ram: config.ram,
        provider_version: infer_provider_version(config),
        tps_state: TpsCommandState::Unknown,
        latest_sample: None,
        generation,
        stop_requested: false,
        stop_requested_at: None,
        slow_stop_said: false,
        restart_cancel: None,
        playit_stop: None,
        tunnel_address: None,
        java_executable: None,
        auto_restart: false,
        ever_online: false,
        force_killed: false,
        sleep_enabled: false,
        sleep_idle_minutes: 15,
        sleep_motd: default_sleep_motd(),
        sleep_requested: false,
        sleep_stop: None,
        upnp_stop: None,
        upnp_address: None,
        upnp_error: None,
        internal_port: None,
        port_holders: None,
        wake_relay: None,
    }
}

/// A start in progress: the key is claimed (see `start_server_internal`) but the
/// JVM isn't attached yet. `Stopping` means a stop/force-kill cancelled it.
pub(super) fn is_start_reservation(runtime: &ServerRuntime) -> bool {
    runtime.child.is_none()
        && runtime.pid.is_none()
        && runtime.java_executable.is_some()
        && matches!(
            runtime.state,
            LifecycleState::Starting | LifecycleState::Stopping
        )
}

/// A server mserve found running but didn't spawn: owned runtimes (including
/// start reservations and sleeping servers) always record their Java executable.
pub(super) fn is_adopted(runtime: &ServerRuntime) -> bool {
    runtime.child.is_none() && runtime.java_executable.is_none()
}

pub(super) const ADOPTED_SERVER_ERROR: &str = "This server was started outside mserve. Stop it there (or use Force Kill) before starting it from mserve.";

/// Whether a start may replace the key's `existing` entry. On success, returns
/// the port a sleeping server's wake listener holds (the start must wait for it).
pub(super) fn check_start_over_existing(
    existing: &mut ServerRuntime,
) -> Result<Option<u16>, String> {
    if is_start_reservation(existing) {
        return Err("Server is already starting.".to_string());
    }
    // A child that has exited is still the supervisor's to reap: only it emits
    // the terminal event, runs the on-close backup and releases the pid from
    // the app's lifetime, and replacing the entry would make it quit without.
    match existing.child.as_mut().map(|child| child.try_wait()) {
        Some(Ok(None)) => return Err("Server is already running.".to_string()),
        Some(Ok(Some(_))) => {
            return Err("Server is still shutting down. Try again in a moment.".to_string());
        }
        _ => {}
    }
    if is_adopted(existing) {
        return Err(ADOPTED_SERVER_ERROR.to_string());
    }
    if matches!(existing.state, LifecycleState::Sleeping) {
        return Ok(Some(existing.server_port));
    }
    Ok(None)
}

/// Whether a start may claim its server now.
#[derive(Debug, PartialEq)]
pub(super) enum StartClaim {
    /// Yes. Holds the port of the sleeping run it replaces, if any.
    Clear(Option<u16>),
    /// Not before the backup that took the slot since the start waited for it.
    BackupRunning,
    /// No, and it needn't: another start claimed the server while this one was
    /// waiting (a restart pressed meanwhile, say).
    StartedMeanwhile,
}

/// Whether another start than the run `known` (`None`: there was none) has the
/// server: it is up, or coming up.
pub(super) fn is_started_anew(
    processes: &HashMap<String, ServerRuntime>,
    key: &str,
    known: Option<u64>,
) -> bool {
    processes.get(key).is_some_and(|runtime| {
        Some(runtime.generation) != known
            && (runtime.child.is_some() || is_start_reservation(runtime))
    })
}

/// The checks of a start that must hold until its reservation is in `guard`, the
/// locked `processes`. A backup takes its slot first and then looks for the
/// reservation (see `is_booting`), so none can copy the world while it boots.
/// `known` is the run the server had when this start was asked for.
pub(super) fn check_start_claim(
    processes: &Processes,
    guard: &mut HashMap<String, ServerRuntime>,
    key: &str,
    known: Option<u64>,
) -> Result<StartClaim, String> {
    refuse_while_quitting(processes)?;
    if is_started_anew(guard, key, known) {
        return Ok(StartClaim::StartedMeanwhile);
    }
    if is_restoring(key) {
        return Err(
            "A backup is being restored for this server. Try again when it's done.".to_string(),
        );
    }
    let sleeping_port = match guard.get_mut(key) {
        Some(existing) => check_start_over_existing(existing)?,
        None => None,
    };
    if is_backup_slot_taken(key) {
        return Ok(StartClaim::BackupRunning);
    }
    Ok(StartClaim::Clear(sleeping_port))
}

/// How long a start waits for the wake listener to close its socket. Covers a
/// client it is still serving (the handshake and Login Start reads time out).
const LISTENER_EXIT_WAIT: Duration = Duration::from_secs(6);

/// What kept a sleeping server reachable while it napped: the wake listener (or
/// the seamless-wake relay) on its port, the playit agent and the UPnP forward.
/// A start that replaces the sleeping entry takes them over, so they keep
/// working through its prepare step, and lets go of them right before it spawns
/// Java, unless the new run keeps the relay (see [`WakeHandoff::keep_relay`]).
/// Dropping the handoff lets go too, so a start that fails earlier never leaves
/// the port held.
pub(super) struct WakeHandoff {
    /// The port the wake listener holds.
    pub(super) port: u16,
    listener_stop: Option<Arc<AtomicBool>>,
    relay: Option<WakeRelay>,
    access: PublicAccess,
}

/// The playit agent and UPnP forward of a run, moving to the next one.
/// Dropped, they are stopped.
#[derive(Default)]
pub(super) struct PublicAccess {
    playit_stop: Option<CancellationToken>,
    tunnel_address: Option<String>,
    upnp_stop: Option<CancellationToken>,
    upnp_address: Option<String>,
}

impl PublicAccess {
    pub(super) fn has_tunnel(&self) -> bool {
        self.playit_stop.is_some()
    }

    /// Only a forward the router already granted moves on. One still being
    /// claimed reports to the old run, so the new run asks again instead.
    pub(super) fn has_upnp(&self) -> bool {
        self.upnp_stop.is_some() && self.upnp_address.is_some()
    }

    /// Hands them to the new run's runtime. A forward still being claimed is
    /// stopped (when this is dropped) rather than handed over.
    pub(super) fn attach(mut self, runtime: &mut ServerRuntime) {
        runtime.playit_stop = self.playit_stop.take();
        runtime.tunnel_address = self.tunnel_address.take();
        if self.has_upnp() {
            runtime.upnp_stop = self.upnp_stop.take();
            runtime.upnp_address = self.upnp_address.take();
        }
    }
}

impl Drop for PublicAccess {
    fn drop(&mut self) {
        if let Some(stop) = self.playit_stop.take() {
            stop.cancel();
        }
        if let Some(stop) = self.upnp_stop.take() {
            stop.cancel();
        }
    }
}

impl WakeHandoff {
    pub(super) fn take_from(runtime: &mut ServerRuntime, port: u16) -> Self {
        WakeHandoff {
            port,
            listener_stop: runtime.sleep_stop.take(),
            relay: runtime.wake_relay.take(),
            access: PublicAccess {
                playit_stop: runtime.playit_stop.take(),
                tunnel_address: runtime.tunnel_address.take(),
                upnp_stop: runtime.upnp_stop.take(),
                upnp_address: runtime.upnp_address.take(),
            },
        }
    }

    /// The sleeping run's relay, with its tunnel and router forward, for a new
    /// run that relays the same public port: a join it holds is then let in
    /// instead of dropped. `None` when the relay holds another port or address.
    pub(super) fn keep_relay(
        &mut self,
        bind_host: &str,
        port: u16,
    ) -> Option<(WakeRelay, PublicAccess)> {
        if !self
            .relay
            .as_ref()
            .is_some_and(|relay| relay.holds(bind_host, port))
        {
            return None;
        }
        let relay = self.relay.take()?;
        Some((relay, std::mem::take(&mut self.access)))
    }

    /// Stops the wake listener (or relay) and waits (bounded) until it has
    /// closed its socket, then stops the old run's tunnel and router forward.
    pub(super) fn release(mut self) {
        let listener = self.listener_stop.take();
        if let Some(flag) = &listener {
            flag.store(true, Ordering::Relaxed);
        }
        if let Some(relay) = self.relay.take() {
            relay.shutdown_and_wait(LISTENER_EXIT_WAIT);
        }
        drop(self);
        if let Some(flag) = listener {
            wait_for_listener_exit(&flag, LISTENER_EXIT_WAIT);
        }
    }
}

impl Drop for WakeHandoff {
    fn drop(&mut self) {
        if let Some(flag) = self.listener_stop.take() {
            flag.store(true, Ordering::Relaxed);
        }
        // The relay and the public access stop as they drop.
    }
}

/// How long a start waits for a supervisor to reap its exiting child. The
/// supervisor polls every 5s while online, plus its probe time.
pub(super) const REAP_WAIT: Duration = Duration::from_secs(8);

/// Waits (lock released between polls) while the key's child has exited, or
/// was force killed, but its supervisor hasn't reaped it yet. Force Kill marks
/// the server offline in the UI as soon as the kill is sent, so a Start right
/// after it lands here instead of failing with "still shutting down".
pub(super) fn wait_for_supervisor_reap(processes: &Processes, key: &str, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    loop {
        let reaping = processes.lock().is_ok_and(|mut guard| {
            guard.get_mut(key).is_some_and(|runtime| {
                let force_killed = runtime.force_killed;
                runtime
                    .child
                    .as_mut()
                    .is_some_and(|child| force_killed || matches!(child.try_wait(), Ok(Some(_))))
            })
        });
        if !reaping || Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Directories of the servers whose process mserve owns (or is spawning), i.e.
/// the ones a real quit kills. Sleeping servers have no process (just a wake
/// listener) and adopted servers aren't mserve's to kill, so neither counts
/// toward the close warning.
pub(in crate::app) fn owned_running_server_directories(
    processes: &HashMap<String, ServerRuntime>,
) -> Vec<String> {
    processes
        .values()
        .filter(|r| r.child.is_some() || is_start_reservation(r))
        .map(|r| r.directory.clone())
        .collect()
}

/// Drops a failed start's reservation (only while it is still ours) and reports
/// the server offline — unless a newer runtime has taken the key since.
pub(super) fn release_reservation(
    processes: &Processes,
    key: &str,
    generation: u64,
    directory: &str,
    server_port: u16,
    app: &tauri::AppHandle,
) {
    let removed = remove_if_current(processes, key, generation).is_some();
    let replaced = processes.lock().is_ok_and(|guard| guard.contains_key(key));
    if removed || !replaced {
        let _ = app.emit(
            "server-runtime-state",
            offline_state_event(directory.to_string(), server_port),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::Processes;
    use super::super::test_support::runtime_with_exited_child;
    use super::*;
    use crate::app::support::{is_booting, try_claim_auto_backup};
    use std::sync::{Arc, Mutex};

    #[test]
    fn start_refuses_an_exited_child_its_supervisor_has_not_reaped() {
        // Regression (BUG-021): the start reaped the dead child and replaced the
        // entry, so the old supervisor quit on the generation mismatch and its
        // terminal handling (event, on-close backup, releasing the pid from the
        // app's lifetime on Linux) never ran.
        let mut runtime = runtime_with_exited_child();

        let error = check_start_over_existing(&mut runtime).unwrap_err();
        assert!(error.contains("still shutting down"), "{error}");
        assert!(
            !error.contains('\u{2014}'),
            "no em dash in UI copy: {error}"
        );
        // Left for its supervisor to finish.
        assert!(runtime.child.is_some());
        assert!(runtime.pid.is_some());
    }

    #[test]
    fn start_waits_for_the_supervisor_to_reap_an_exited_child() {
        // BUG-021: Force Kill shows the server offline before the supervisor
        // reaps it, so a Start right after waits for the reap instead of failing.
        let processes: Processes = Arc::new(Mutex::new(HashMap::from([(
            "a".to_string(),
            runtime_with_exited_child(),
        )])));
        let supervisor = {
            let processes = processes.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                processes.lock().unwrap().remove("a");
            })
        };

        let started = Instant::now();
        wait_for_supervisor_reap(&processes, "a", Duration::from_secs(30));
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(!processes.lock().unwrap().contains_key("a"));
        supervisor.join().unwrap();

        // A reap that never comes gives up after the timeout.
        processes
            .lock()
            .unwrap()
            .insert("a".to_string(), runtime_with_exited_child());
        wait_for_supervisor_reap(&processes, "a", Duration::from_millis(200));
        assert!(processes.lock().unwrap()["a"].child.is_some());
    }

    #[test]
    fn a_start_waits_for_a_backup_that_slipped_in_before_its_claim() {
        // BUG-116: the slot was only looked at well before the claim.
        let key = "c:/servers/backup-before-claim";
        let processes = Processes::default();
        let check = || check_start_claim(&processes, &mut processes.lock().unwrap(), key, None);
        assert_eq!(check(), Ok(StartClaim::Clear(None)));

        let backup = try_claim_auto_backup(key).unwrap();
        assert_eq!(check(), Ok(StartClaim::BackupRunning));

        drop(backup);
        assert_eq!(check(), Ok(StartClaim::Clear(None)));
    }

    #[test]
    fn a_start_overtaken_while_it_waited_is_not_a_failure() {
        // BUG-117: a restart pressed while a start waits for a backup may get the
        // server first. The waiting start used to fail then.
        let key = "a";
        let mut reservation = runtime_with_exited_child();
        reservation.child = None;
        reservation.pid = None;
        reservation.state = LifecycleState::Starting;
        reservation.generation = 2;
        let processes: Processes = Arc::new(Mutex::new(
            [(key.to_string(), reservation)].into_iter().collect(),
        ));
        let check =
            |known| check_start_claim(&processes, &mut processes.lock().unwrap(), key, known);

        assert_eq!(check(None), Ok(StartClaim::StartedMeanwhile));
        assert_eq!(check(Some(1)), Ok(StartClaim::StartedMeanwhile));
        // Already starting when this start was asked for.
        assert!(check(Some(2)).is_err());
    }

    #[test]
    fn a_start_and_a_backup_beginning_at_once_never_both_go_ahead() {
        // BUG-116, over many tries at the same moment.
        let key = "c:/servers/start-meets-backup";
        for _ in 0..500 {
            let processes = Processes::default();
            let together = Arc::new(std::sync::Barrier::new(2));
            let start = std::thread::spawn({
                let (processes, together) = (processes.clone(), together.clone());
                move || {
                    together.wait();
                    let mut guard = processes.lock().unwrap();
                    let claim = check_start_claim(&processes, &mut guard, key, None).unwrap();
                    if claim == StartClaim::BackupRunning {
                        return false;
                    }
                    let mut reservation = new_runtime(
                        key.to_string(),
                        key,
                        &RuntimeServerConfig::default(),
                        "127.0.0.1".to_string(),
                        25565,
                        1,
                        LifecycleState::Starting,
                    );
                    reservation.java_executable = Some("java".to_string());
                    guard.insert(key.to_string(), reservation);
                    true
                }
            });
            // Held until the start has decided, like a backup that is copying.
            together.wait();
            let slot = try_claim_auto_backup(key).unwrap();
            let backs_up = !is_booting(&processes, key);
            let starts = start.join().unwrap();
            drop(slot);

            assert!(!(starts && backs_up));
        }
    }

    /// A sleeping runtime plus a stand-in wake listener: a thread that holds the
    /// listener flag until it is set, like the real one, then sets `exited`.
    struct Sleeping {
        runtime: ServerRuntime,
        listener: std::thread::JoinHandle<()>,
        exited: Arc<AtomicBool>,
        playit: CancellationToken,
        upnp: CancellationToken,
    }

    fn sleeping_runtime() -> Sleeping {
        let mut runtime = new_runtime(
            "C:/servers/a".to_string(),
            "a",
            &super::super::test_support::config(Some("manual")),
            "127.0.0.1".to_string(),
            25565,
            1,
            LifecycleState::Sleeping,
        );
        let flag = Arc::new(AtomicBool::new(false));
        let exited = Arc::new(AtomicBool::new(false));
        let (thread_flag, thread_exited) = (flag.clone(), exited.clone());
        let listener = std::thread::spawn(move || {
            while !thread_flag.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
            // The real listener closes its socket here, before the flag goes.
            std::thread::sleep(Duration::from_millis(50));
            thread_exited.store(true, Ordering::Relaxed);
        });
        let (playit, upnp) = (CancellationToken::new(), CancellationToken::new());
        runtime.sleep_stop = Some(flag);
        runtime.playit_stop = Some(playit.clone());
        runtime.upnp_stop = Some(upnp.clone());
        Sleeping {
            runtime,
            listener,
            exited,
            playit,
            upnp,
        }
    }

    #[test]
    fn a_wake_keeps_the_listener_until_the_handoff_lets_go() {
        let mut sleeping = sleeping_runtime();
        let handoff = WakeHandoff::take_from(&mut sleeping.runtime, 25565);
        // The entry gives everything up (the reservation replaces it), but the
        // listener, tunnel and forward keep running through prepare.
        assert!(sleeping.runtime.sleep_stop.is_none());
        assert!(sleeping.runtime.playit_stop.is_none());
        assert!(sleeping.runtime.upnp_stop.is_none());
        drop(sleeping.runtime);
        std::thread::sleep(Duration::from_millis(30));
        assert!(!sleeping.exited.load(Ordering::Relaxed));
        assert!(!sleeping.playit.is_cancelled() && !sleeping.upnp.is_cancelled());

        assert_eq!(handoff.port, 25565);
        handoff.release();
        // Returns only once the listener let go of its socket.
        assert!(sleeping.exited.load(Ordering::Relaxed));
        assert!(sleeping.playit.is_cancelled() && sleeping.upnp.is_cancelled());
        sleeping.listener.join().unwrap();
    }

    #[test]
    fn a_start_that_fails_before_the_spawn_still_frees_the_port() {
        let mut sleeping = sleeping_runtime();
        let handoff = WakeHandoff::take_from(&mut sleeping.runtime, 25565);
        drop(handoff);
        assert!(sleeping.playit.is_cancelled() && sleeping.upnp.is_cancelled());
        sleeping.listener.join().unwrap();
        assert!(sleeping.exited.load(Ordering::Relaxed));
    }
}
