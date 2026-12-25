//! The messages Windows sends when a session ends, sent to this test's own
//! windows only. Nothing here broadcasts or shuts anything down.

use super::*;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Shutdown::ShutdownBlockReasonQuery;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, PostMessageW, SendMessageW, WM_APP,
};

#[derive(Default)]
struct App {
    work: Cell<bool>,
    quits: Cell<u32>,
    polls: Cell<u32>,
    /// What the window behind the guard (tao's, in the app) got to see.
    ends_seen: Cell<u32>,
    posted_handled: Cell<bool>,
}

struct FakeSession(Rc<App>);

impl SessionHost for FakeSession {
    fn has_unsaved_work(&self) -> bool {
        self.0.work.get()
    }

    fn begin_quit(&self) {
        self.0.quits.set(self.0.quits.get() + 1);
    }

    fn released(&self) -> bool {
        self.0.polls.set(self.0.polls.get() + 1);
        // The app's quit exits instead. Give up after a while so a broken
        // message loop fails the test rather than hanging it.
        self.0.posted_handled.get() || self.0.polls.get() > 100
    }
}

unsafe extern "system" fn record(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    app: usize,
) -> LRESULT {
    let app = unsafe { &*(app as *const App) };
    match message {
        WM_ENDSESSION => app.ends_seen.set(app.ends_seen.get() + 1),
        WM_APP => app.posted_handled.set(true),
        _ => {}
    }
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

fn hidden_window() -> HWND {
    let window = unsafe {
        CreateWindowExW(
            0,
            wide("STATIC").as_ptr(),
            null(),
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
    assert!(!window.is_null());
    window
}

fn send(window: HWND, message: u32, wparam: WPARAM) -> LRESULT {
    unsafe { SendMessageW(window, message, wparam, 0) }
}

fn block_reason(window: HWND) -> Option<String> {
    let mut text = [0u16; 128];
    let mut length = text.len() as u32;
    let found = unsafe { ShutdownBlockReasonQuery(window, text.as_mut_ptr(), &mut length) };
    (found != 0)
        .then(|| String::from_utf16_lossy(&text))
        .map(|text| text.trim_end_matches('\0').to_string())
        .filter(|text| !text.is_empty())
}

struct Fixture {
    app: Rc<App>,
    other: HWND,
    owner: HWND,
}

/// A window that was there first, like tao's, and the guard in front of it.
fn fixture() -> Fixture {
    let app = Rc::new(App::default());
    let other = hidden_window();
    unsafe {
        SetWindowSubclass(other, Some(record), 1, Rc::as_ptr(&app) as usize);
    }
    let owner = install(Box::new(FakeSession(app.clone()))).expect("window");
    Fixture { app, other, owner }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.owner);
            DestroyWindow(self.other);
        }
    }
}

#[test]
fn with_nothing_to_save_the_session_ends_as_usual() {
    let Fixture {
        ref app,
        other,
        owner,
    } = fixture();

    assert_eq!(send(other, WM_QUERYENDSESSION, 0), 1);
    assert_eq!(block_reason(owner), None);
    send(other, WM_ENDSESSION, 1);

    assert_eq!(app.quits.get(), 0);
    assert_eq!(app.ends_seen.get(), 1);
    assert_eq!(app.polls.get(), 0);
}

#[test]
fn a_session_end_called_off_stops_nothing() {
    let fixture = fixture();
    fixture.app.work.set(true);

    assert_eq!(send(fixture.other, WM_QUERYENDSESSION, 0), 1);
    assert_eq!(
        block_reason(fixture.owner).as_deref(),
        Some("Saving your Minecraft servers")
    );
    send(fixture.other, WM_ENDSESSION, 0);

    assert_eq!(fixture.app.quits.get(), 0);
    assert_eq!(fixture.app.ends_seen.get(), 1);
}

#[test]
fn a_session_end_starts_the_quit_and_is_held_until_it_ends() {
    let fixture = fixture();
    fixture.app.work.set(true);
    unsafe {
        PostMessageW(fixture.other, WM_APP, 0, 0);
    }

    assert_eq!(send(fixture.other, WM_ENDSESSION, 1), 0);

    assert_eq!(fixture.app.quits.get(), 1);
    // Messages were handled while holding, and tao's window never saw the end.
    assert!(fixture.app.posted_handled.get());
    assert_eq!(fixture.app.ends_seen.get(), 0);

    // Once held it stays held, also when the last server has just gone.
    fixture.app.work.set(false);
    send(fixture.other, WM_ENDSESSION, 1);
    assert_eq!(fixture.app.ends_seen.get(), 0);
}

#[test]
fn the_block_reason_follows_the_work_without_being_asked() {
    let fixture = fixture();
    let pump_until = |blocked: bool| {
        let started = Instant::now();
        let mut message: MSG = unsafe { std::mem::zeroed() };
        while block_reason(fixture.owner).is_some() != blocked {
            assert!(started.elapsed() < Duration::from_secs(10), "no timer");
            unsafe {
                while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&message);
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };

    fixture.app.work.set(true);
    pump_until(true);
    fixture.app.work.set(false);
    pump_until(false);
}

#[test]
fn a_window_made_later_holds_the_session_too() {
    let fixture = fixture();
    fixture.app.work.set(true);
    let later = hidden_window();

    send(fixture.owner, WM_TIMER, ID);
    send(later, WM_ENDSESSION, 1);

    assert_eq!(fixture.app.quits.get(), 1);
    unsafe {
        DestroyWindow(later);
    }
}
