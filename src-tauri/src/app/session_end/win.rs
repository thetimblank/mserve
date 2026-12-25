//! The Windows side, on the main thread.
//!
//! A hidden top-level window holds the block reason and a timer that keeps it
//! registered while there is something to save: an app with no visible window
//! needs one to be waited for. Every window of the thread is watched, because
//! tao's own handling of `WM_ENDSESSION` (on its hidden event window) tears its
//! event loop down, which would abort mserve in the middle of the quit. Windows
//! made later, like the main window rebuilt after background mode, are picked up
//! by the timer, so they hold the session too.

use crate::app::RuntimeState;
use crate::app::commands::{begin_quit, has_work_to_save};
use std::cell::Cell;
use std::ptr::{null, null_mut};
use tauri::Manager;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, TRUE, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows_sys::Win32::System::Threading::{GetCurrentThreadId, SetProcessShutdownParameters};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, EnumThreadWindows, MSG, MsgWaitForMultipleObjects,
    PM_REMOVE, PeekMessageW, QS_ALLINPUT, SetTimer, TranslateMessage, WM_ENDSESSION, WM_NCDESTROY,
    WM_QUERYENDSESSION, WM_TIMER, WS_OVERLAPPED,
};

/// What Windows shows next to mserve while it waits.
const BLOCK_REASON: &str = "Saving your Minecraft servers";
/// The highest level an application may ask for. Windows ends the higher levels
/// first, so mserve gets to stop the servers before their processes (at the
/// default 0x280, not inherited) are told to close.
const SHUTDOWN_LEVEL: u32 = 0x3FF;
/// The id of the timer and of the window subclass.
const ID: usize = 0x6D73;
const CHECK_EVERY_MS: u32 = 1000;

/// What the watched windows need from the app (a fake stands in for it in the
/// tests).
trait SessionHost {
    /// Whether exiting now would lose something.
    fn has_unsaved_work(&self) -> bool;
    /// Starts the quit, which ends the process.
    fn begin_quit(&self);
    /// Whether to stop holding the session open. The app never does.
    fn released(&self) -> bool {
        false
    }
}

struct AppSession(tauri::AppHandle);

impl SessionHost for AppSession {
    fn has_unsaved_work(&self) -> bool {
        has_work_to_save(&self.0.state::<RuntimeState>().processes)
    }

    fn begin_quit(&self) {
        begin_quit(&self.0);
    }
}

struct Guard {
    host: Box<dyn SessionHost>,
    /// The hidden window the block reason and the timer are on.
    owner: HWND,
    blocking: Cell<bool>,
    /// The session is ending and is being held open.
    held: Cell<bool>,
}

impl Guard {
    /// Watches every window the calling thread has now. Watching one again
    /// changes nothing.
    fn watch_windows(&'static self) {
        unsafe {
            EnumThreadWindows(
                GetCurrentThreadId(),
                Some(watch_window),
                std::ptr::from_ref(self) as LPARAM,
            );
        }
    }

    /// Registers or withdraws the block reason.
    fn set_blocking(&self, blocking: bool) {
        if self.blocking.get() == blocking {
            return;
        }
        let done = unsafe {
            if blocking {
                ShutdownBlockReasonCreate(self.owner, wide(BLOCK_REASON).as_ptr())
            } else {
                ShutdownBlockReasonDestroy(self.owner)
            }
        };
        if done != 0 {
            self.blocking.set(blocking);
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub(super) fn install_for_app(app: &tauri::AppHandle) {
    unsafe {
        SetProcessShutdownParameters(SHUTDOWN_LEVEL, 0);
    }
    if install(Box::new(AppSession(app.clone()))).is_none() {
        eprintln!("[Shutdown] Could not watch for Windows shutting down.");
    }
}

/// Watches the calling thread's windows, the hidden one it creates included.
/// Returns that window.
fn install(host: Box<dyn SessionHost>) -> Option<HWND> {
    // Top-level and never shown: a message-only window gets no broadcasts.
    let owner = unsafe {
        CreateWindowExW(
            0,
            wide("STATIC").as_ptr(),
            wide("MSERVE").as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        )
    };
    if owner.is_null() {
        return None;
    }
    // Lives as long as the windows, which is as long as the app.
    let guard: &'static Guard = Box::leak(Box::new(Guard {
        host,
        owner,
        blocking: Cell::new(false),
        held: Cell::new(false),
    }));
    guard.watch_windows();
    unsafe {
        SetTimer(owner, ID, CHECK_EVERY_MS, None);
    }
    Some(owner)
}

unsafe extern "system" fn watch_window(window: HWND, guard: LPARAM) -> i32 {
    unsafe {
        SetWindowSubclass(window, Some(on_message), ID, guard as usize);
    }
    TRUE
}

/// Runs before the window's own handling.
unsafe extern "system" fn on_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    guard: usize,
) -> LRESULT {
    // SAFETY: the pointer is the leaked `Guard` of `install`.
    let guard: &'static Guard = unsafe { &*(guard as *const Guard) };
    match message {
        WM_QUERYENDSESSION => {
            guard.watch_windows();
            guard.set_blocking(guard.host.has_unsaved_work());
            // Yes either way: nothing is stopped until the session really ends.
            return TRUE as LRESULT;
        }
        // Zero means the end was called off, which needs nothing.
        WM_ENDSESSION if wparam != 0 && (guard.held.get() || guard.host.has_unsaved_work()) => {
            guard.held.set(true);
            guard.set_blocking(true);
            guard.host.begin_quit();
            hold(guard);
            // Kept from the window (see the top of the file).
            return 0;
        }
        WM_TIMER if window == guard.owner && wparam == ID => {
            guard.watch_windows();
            guard.set_blocking(guard.host.has_unsaved_work());
            return 0;
        }
        WM_NCDESTROY => unsafe {
            RemoveWindowSubclass(window, Some(on_message), id);
        },
        _ => {}
    }
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

/// Doesn't answer `WM_ENDSESSION` while the quit runs: Windows may end the
/// process as soon as it has the answer. Keeps handling messages, which the
/// quit needs for the window and tray, and so mserve doesn't count as hung.
fn hold(guard: &Guard) {
    // SAFETY: `MSG` is plain data that `PeekMessageW` fills in.
    let mut message: MSG = unsafe { std::mem::zeroed() };
    while !guard.host.released() {
        unsafe {
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            MsgWaitForMultipleObjects(0, null(), 0, 50, QS_ALLINPUT);
        }
    }
}

#[cfg(test)]
mod tests;
