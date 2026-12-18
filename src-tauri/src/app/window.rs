//! The main window, the tray icon and the close flow.

use super::commands::{force_kill_all_servers, owned_running_server_directories};
use super::runtime_types::RuntimeState;
use serde::Serialize;
use tauri::{Emitter, Manager};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AppCloseRequestedPayload {
    running_server_directories: Vec<String>,
}

#[tauri::command]
pub(super) fn confirm_close(_app: tauri::AppHandle) {
    // std::process::exit avoids the "Failed to unregister class Chrome_WidgetWin_0"
    // error that occurs when Tauri's webview cleanup races with window destruction.
    std::process::exit(0);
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
/// frontend confirms via `confirm_close` (or force-kills first if servers run).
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
        emit_close_requested(window.app_handle());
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

/// Tray "Quit" handler. If the UI is open, route through the normal close flow so
/// the running-servers warning can intervene. If we're backgrounded (no window to
/// host the dialog), force-kill servers and exit directly.
fn quit_app(app: &tauri::AppHandle) {
    if app.get_webview_window("main").is_some() {
        emit_close_requested(app);
        show_main_window(app);
        return;
    }

    let state: tauri::State<'_, RuntimeState> = app.state();
    let _ = force_kill_all_servers(state);
    // Give the OS a moment to actually terminate the processes before exit.
    std::thread::sleep(std::time::Duration::from_millis(500));
    std::process::exit(0);
}

/// Build the system tray icon shown while the app runs in the background (and
/// always, so the user can summon the window or quit). Left-clicking the icon —
/// or the "Open MSERVE" menu item — restores the UI; "Quit MSERVE" exits.
pub(super) fn setup_tray(app: &tauri::AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    use tauri::menu::{MenuBuilder, MenuItemBuilder};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let open_item = MenuItemBuilder::with_id("open", "Open MSERVE").build(app)?;
    let quit_item = MenuItemBuilder::with_id("quit", "Quit MSERVE").build(app)?;
    let menu = MenuBuilder::new(app)
        .items(&[&open_item, &quit_item])
        .build()?;

    let mut tray_builder = TrayIconBuilder::with_id("main-tray")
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
