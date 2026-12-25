//! Keeps a Windows shutdown, restart or sign-out, and a Linux logout, from
//! cutting the servers off mid-save: each starts the same quit as "Stop servers
//! and quit" (`commands/runtime/quit.rs`), without a dialog.
//!
//! Windows (`session_end/win.rs`): mserve answers that the session may end and
//! then does the quit inside `WM_ENDSESSION`, which Windows waits for while a
//! block reason is registered. Windows ends each program before it asks the
//! next, and mserve is asked first, so a shutdown another program cancels has
//! usually stopped the servers already; they stay stopped. Linux (`session_end/unix.rs`): SIGTERM, SIGINT and SIGHUP start
//! the quit.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod win;

/// Starts listening. Call on the main thread, once the windows and the tray
/// exist.
pub(super) fn install(app: &tauri::AppHandle) {
    #[cfg(windows)]
    win::install_for_app(app);
    #[cfg(unix)]
    unix::install(app);
    #[cfg(not(any(windows, unix)))]
    let _ = app;
}
