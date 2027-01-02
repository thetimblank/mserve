//! The main window, the tray icon and the close flow.

use super::commands::{FORCE_BACKSTOP, QuitProgress, begin_quit, owned_running_server_directories};
use super::runtime_types::RuntimeState;
use super::support::{
    exit_instead_of_updating, is_installing_update, is_quitting, is_stopping_for_update,
    request_force_quit,
};
use serde::Serialize;
use std::sync::Mutex;
use tauri::menu::MenuItem;
use tauri::{Emitter, Manager, Wry};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AppCloseRequestedPayload {
    running_server_directories: Vec<String>,
}

const TRAY_ID: &str = "main-tray";
const QUIT_LABEL: &str = "Quit MSERVE";
const FORCE_QUIT_LABEL: &str = "Force quit (unsaved progress is lost)";

/// The tray's quit item, renamed while quitting.
struct TrayQuitItem(MenuItem<Wry>);

/// What the tray last showed about a quit, so it's only changed when it differs.
static TRAY_QUIT_TEXT: Mutex<String> = Mutex::new(String::new());

/// The go-ahead to close: stops the owned servers, waits for them and exits
/// (see `commands/runtime/quit.rs`). Exits at once when nothing is running.
#[tauri::command]
pub(super) fn confirm_close(app: tauri::AppHandle) {
    begin_quit(&app);
}

/// Stops waiting: kills whatever is still running and exits.
#[tauri::command]
pub(super) fn force_quit(app: tauri::AppHandle) {
    let processes = app.state::<RuntimeState>().processes.clone();
    // Stopping for an update: kill what is left and go on to install it.
    if is_stopping_for_update(&processes) {
        request_force_quit(&processes);
        return;
    }
    // Whatever the quit is stuck on, the user gets out. Exiting takes the
    // servers along (job object, process groups).
    std::thread::spawn(|| {
        std::thread::sleep(FORCE_BACKSTOP);
        std::process::exit(0);
    });
    begin_quit(&app);
    request_force_quit(&processes);
}

/// Tells the window (if there is one) and the tray what a quit is waiting for.
pub(in crate::app) fn show_quit_progress(app: &tauri::AppHandle, progress: &QuitProgress) {
    let _ = app.emit("app-quit-progress", progress);

    // The tray item forces the quit from now on, also when the window can't.
    let stopping = progress.stopping.len();
    let installing = progress.for_update && stopping == 0 && progress.finishing.is_empty();
    let waiting_for = match stopping {
        0 if installing => "installing an update".to_string(),
        0 => "finishing backups".to_string(),
        1 => "stopping 1 server".to_string(),
        count => format!("stopping {count} servers"),
    };
    let Ok(mut shown) = TRAY_QUIT_TEXT.lock() else {
        return;
    };
    if *shown == waiting_for {
        return;
    }
    shown.clone_from(&waiting_for);
    set_tray(
        app,
        FORCE_QUIT_LABEL,
        format!("MSERVE is closing: {waiting_for}"),
    );
}

/// An update that didn't install: takes the quit back off the window and tray.
pub(in crate::app) fn clear_quit_progress(app: &tauri::AppHandle) {
    let _ = app.emit("app-quit-cancelled", ());
    let Ok(mut shown) = TRAY_QUIT_TEXT.lock() else {
        return;
    };
    shown.clear();
    set_tray(app, QUIT_LABEL, "MSERVE".to_string());
}

/// Sets the tray's quit item and tooltip without waiting for the main thread: a
/// quit must not hang on one that is holding a Windows shutdown open.
fn set_tray(app: &tauri::AppHandle, quit_text: &'static str, tooltip: String) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(item) = handle.try_state::<TrayQuitItem>() {
            let _ = item.0.set_text(quit_text);
        }
        // Linux trays have no tooltip: the menu text is what shows there.
        if let Some(tray) = handle.tray_by_id(TRAY_ID) {
            let _ = tray.set_tooltip(Some(tooltip));
        }
    });
}

/// Set once the frontend has finished booting and swapped the splash for the
/// main window, so the splash-timeout fallback doesn't re-show/re-focus it.
pub(super) static STARTUP_COMPLETED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[tauri::command]
pub(super) fn complete_startup(app: tauri::AppHandle) {
    STARTUP_COMPLETED.store(true, std::sync::atomic::Ordering::Relaxed);
    if let Some(main_window) = app.get_webview_window("main") {
        let _ = main_window.show();
        let _ = main_window.set_focus();
    }

    if let Some(splash_window) = app.get_webview_window("splashscreen") {
        let _ = splash_window.close();
    }
}

/// Directories of every server whose process mserve owns and would kill on a
/// real quit — used to warn the user first.
fn running_server_directories(app: &tauri::AppHandle) -> Vec<String> {
    let state: tauri::State<'_, RuntimeState> = app.state();
    let guard = state
        .processes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    owned_running_server_directories(&guard)
}

/// Emit `app-close-requested` so the frontend can prompt before shutdown. The
/// frontend confirms via `confirm_close`.
fn emit_close_requested(app: &tauri::AppHandle) {
    let _ = app.emit(
        "app-close-requested",
        AppCloseRequestedPayload {
            running_server_directories: running_server_directories(app),
        },
    );
}

/// Window-event handler: on a main-window close request, veto the OS close and
/// route through the frontend close flow (warn about running servers).
///
/// Extracted from the builder chain so it compiles as its own symbol rather than
/// being inlined into the (otherwise enormous) `run` closure.
pub(super) fn on_main_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    if window.label() == "main"
        && let tauri::WindowEvent::CloseRequested { api, .. } = event
    {
        api.prevent_close();
        // Already quitting: its dialog is up.
        if !is_quitting(&window.state::<RuntimeState>().processes) {
            emit_close_requested(window.app_handle());
        }
    }
}

/// Bring the UI back from background mode. If the main window still exists just
/// show + focus it; otherwise rebuild it (the webview was destroyed by
/// `run_in_background`). Mirrors the `main` window config in `tauri.conf.json`;
/// the window-state plugin restores the last size/position.
fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }

    let _ =
        tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
            .title("MSERVE")
            .decorations(false)
            .inner_size(DEFAULT_WINDOW_SIZE.0, DEFAULT_WINDOW_SIZE.1)
            .min_inner_size(940.0, 640.0)
            .center()
            .build();
}

/// mserve was opened again (`app/single_instance.rs`): show this one.
pub(super) fn show_for_later_launch(app: &tauri::AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        // Still starting: the main window stays hidden until its page is ready.
        if let Some(splash) = handle.get_webview_window("splashscreen") {
            let _ = splash.set_focus();
            return;
        }
        show_main_window(&handle);
    });
}

/// Tray "Quit" handler. With the UI open, route through the normal close flow so
/// the running-servers warning can intervene. Backgrounded (no window to host the
/// dialog), stop the servers and exit. While quitting the item reads "Force
/// quit" and does that. Runs on the event thread, so nothing here waits.
fn quit_app(app: &tauri::AppHandle) {
    let processes = app.state::<RuntimeState>().processes.clone();
    if is_quitting(&processes) {
        // The installer is being launched: ending mserve now could stop it.
        if !is_installing_update(&processes) {
            // From the tray this means quit, not go on with the update.
            exit_instead_of_updating(&processes);
            force_quit(app.clone());
        }
        return;
    }
    // A frontend that never booted can't answer the close request.
    let has_window = app.get_webview_window("main").is_some();
    if has_window && STARTUP_COMPLETED.load(std::sync::atomic::Ordering::Relaxed) {
        emit_close_requested(app);
        show_main_window(app);
        return;
    }

    begin_quit(app);
}

/// Build the system tray icon shown while the app runs in the background (and
/// always, so the user can summon the window or quit). Left-clicking the icon —
/// or the "Open MSERVE" menu item — restores the UI; "Quit MSERVE" exits.
pub(super) fn setup_tray(app: &tauri::AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    use tauri::menu::{MenuBuilder, MenuItemBuilder};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let open_item = MenuItemBuilder::with_id("open", "Open MSERVE").build(app)?;
    let quit_item = MenuItemBuilder::with_id("quit", QUIT_LABEL).build(app)?;
    let menu = MenuBuilder::new(app)
        .items(&[&open_item, &quit_item])
        .build()?;
    app.manage(TrayQuitItem(quit_item));

    let mut tray_builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("MSERVE")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main_window(app),
            "quit" => quit_app(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        tray_builder = tray_builder.icon(icon);
    }

    tray_builder.build(app)?;
    Ok(())
}

/// Fallback main-window size (logical px), used when no monitor can be queried.
/// Kept in sync with the `main` window entry in `tauri.conf.json`.
const DEFAULT_WINDOW_SIZE: (f64, f64) = (1440.0, 900.0);
/// Fraction of the monitor's work area the window fills on first launch.
const WINDOW_WORK_AREA_FRACTION: (f64, f64) = (0.78, 0.82);
/// Bounds on the computed size, so a 4K monitor doesn't produce an absurd window
/// and a small laptop still gets a usable one.
const WINDOW_SIZE_BOUNDS: (f64, f64, f64, f64) = (1120.0, 700.0, 1720.0, 1080.0);
/// Breathing room left around the window on small displays.
const WINDOW_WORK_AREA_MARGIN: f64 = 48.0;

/// Size the main window relative to the monitor it opened on and center it.
///
/// Only runs on first launch: once `tauri-plugin-window-state` has written its
/// state file, that plugin owns size/position and we must not clobber the user's
/// last layout. The plugin restores state during window creation (before
/// `setup`), so this runs afterwards and would otherwise override it.
pub(super) fn size_main_window_for_display(app: &tauri::App) {
    let has_saved_state = app
        .path()
        .app_config_dir()
        .map(|dir| {
            dir.join(tauri_plugin_window_state::DEFAULT_FILENAME)
                .exists()
        })
        .unwrap_or(false);
    if has_saved_state {
        return;
    }

    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten());

    let (width, height) = match monitor {
        Some(monitor) => {
            let scale = monitor.scale_factor();
            let area = monitor.work_area().size.to_logical::<f64>(scale);
            let (fw, fh) = WINDOW_WORK_AREA_FRACTION;
            let (min_w, min_h, max_w, max_h) = WINDOW_SIZE_BOUNDS;
            (
                (area.width * fw)
                    .clamp(min_w, max_w)
                    .min(area.width - WINDOW_WORK_AREA_MARGIN)
                    .max(1.0),
                (area.height * fh)
                    .clamp(min_h, max_h)
                    .min(area.height - WINDOW_WORK_AREA_MARGIN)
                    .max(1.0),
            )
        }
        None => DEFAULT_WINDOW_SIZE,
    };

    let _ = window.set_size(tauri::LogicalSize::new(width, height));
    let _ = window.center();
}
