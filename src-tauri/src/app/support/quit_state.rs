//! Whether mserve is quitting, and which run ends a quit still has to wait for.
//! Both are kept per runtime map (the app has one), so nothing outside it is
//! affected. The quit itself is `commands/runtime/quit.rs`.

use crate::app::ServerRuntime;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

type Processes = Arc<Mutex<HashMap<String, ServerRuntime>>>;
type ProcessesRef = Weak<Mutex<HashMap<String, ServerRuntime>>>;

pub(in crate::app) const QUITTING_ERROR: &str =
    "MSERVE is closing, so it can't do that now. Try again after reopening it.";

struct Quit {
    processes: ProcessesRef,
    force: bool,
}

static QUITS: Mutex<Vec<Quit>> = Mutex::new(Vec::new());

fn quits() -> MutexGuard<'static, Vec<Quit>> {
    QUITS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn is_map(held: &ProcessesRef, processes: &Processes) -> bool {
    std::ptr::eq(held.as_ptr(), Arc::as_ptr(processes))
}

/// Marks the app as quitting: from here on nothing starts a server. False when
/// it already was.
pub(in crate::app) fn mark_quitting(processes: &Processes) -> bool {
    let mut quits = quits();
    if quits.iter().any(|quit| is_map(&quit.processes, processes)) {
        return false;
    }
    quits.push(Quit {
        processes: Arc::downgrade(processes),
        force: false,
    });
    true
}

pub(in crate::app) fn is_quitting(processes: &Processes) -> bool {
    quits()
        .iter()
        .any(|quit| is_map(&quit.processes, processes))
}

/// Refuses work a quit must not be interrupted by. Starts check it under the
/// `processes` lock, in the same critical section that claims the server.
pub(in crate::app) fn refuse_while_quitting(processes: &Processes) -> Result<(), String> {
    if is_quitting(processes) {
        return Err(QUITTING_ERROR.to_string());
    }
    Ok(())
}

/// Tells a quit in progress to stop waiting and kill what is left.
pub(in crate::app) fn request_force_quit(processes: &Processes) {
    if let Some(quit) = quits()
        .iter_mut()
        .find(|quit| is_map(&quit.processes, processes))
    {
        quit.force = true;
    }
}

pub(in crate::app) fn is_force_quit_requested(processes: &Processes) -> bool {
    quits()
        .iter()
        .any(|quit| quit.force && is_map(&quit.processes, processes))
}

struct PendingRunEnd {
    id: u64,
    processes: ProcessesRef,
    directory: String,
}

static RUN_ENDS: Mutex<Vec<PendingRunEnd>> = Mutex::new(Vec::new());
static NEXT_RUN_END: AtomicU64 = AtomicU64::new(1);

fn run_ends() -> MutexGuard<'static, Vec<PendingRunEnd>> {
    RUN_ENDS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A supervisor finishing a run that has exited: putting files back, taking the
/// on-close backup. A quit waits until this is dropped.
pub(in crate::app) struct RunEnd(u64);

impl Drop for RunEnd {
    fn drop(&mut self) {
        run_ends().retain(|pending| pending.id != self.0);
    }
}

/// Call with the `processes` lock still held from seeing the exit, so a quit
/// never finds the server gone before its run end is on record.
pub(in crate::app) fn track_run_end(processes: &Processes, directory: &str) -> RunEnd {
    let id = NEXT_RUN_END.fetch_add(1, Ordering::Relaxed);
    run_ends().push(PendingRunEnd {
        id,
        processes: Arc::downgrade(processes),
        directory: directory.to_string(),
    });
    RunEnd(id)
}

/// The directories of the servers whose run end is still being finished.
pub(in crate::app) fn pending_run_ends(processes: &Processes) -> Vec<String> {
    run_ends()
        .iter()
        .filter(|pending| is_map(&pending.processes, processes))
        .map(|pending| pending.directory.clone())
        .collect()
}
