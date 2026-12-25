//! A logout or system shutdown reaches mserve as SIGTERM (a session logout can
//! add SIGHUP), Ctrl+C in a terminal as SIGINT. The handlers are in
//! `support/process/lifetime.rs`, which only records the signal; this starts the
//! quit for it.

use crate::app::commands::begin_quit;
use crate::app::support::{quit_gracefully_on_signals, quit_signal_received};
use std::time::Duration;

const POLL: Duration = Duration::from_millis(200);

pub(super) fn install(app: &tauri::AppHandle) {
    quit_gracefully_on_signals();
    let app = app.clone();
    std::thread::spawn(move || {
        while !quit_signal_received() {
            std::thread::sleep(POLL);
        }
        begin_quit(&app);
    });
}
