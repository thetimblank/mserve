//! Last-resort updater for a release whose frontend never boots.
//!
//! Updates normally go through the frontend (the launch check in
//! `components/app-update-notifier.tsx` and Settings > Updates). A release that ships a
//! frontend which fails to load (a white window, a bad module) takes that path down with
//! it, and every user would have to reinstall by hand. So the backend watches for
//! `complete_startup`: if it still hasn't arrived well after launch, it asks the updater
//! endpoint itself, installs anything newer and restarts into it.
//!
//! Release builds only, so a slow `tauri dev` never installs a published release.

use std::sync::atomic::Ordering;
use std::time::Duration;

use tauri_plugin_updater::UpdaterExt;

use super::commands::{resume_after_failed_update, stop_for_update};
use super::window::STARTUP_COMPLETED;

/// The splash fallback in `setup_app` fires at 8 s, so a frontend that hasn't called
/// `complete_startup` after this long is not just slow.
const STARTUP_GRACE: Duration = Duration::from_secs(90);
/// How often to ask again while the frontend is still down (offline at launch, or the fix
/// isn't published yet).
const RETRY_INTERVAL: Duration = Duration::from_secs(15 * 60);

pub(super) fn spawn(app: tauri::AppHandle) {
    if cfg!(debug_assertions) {
        return;
    }

    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(STARTUP_GRACE).await;
        while !STARTUP_COMPLETED.load(Ordering::Relaxed) {
            match install_newer_release(&app).await {
                // On Windows the installer has already exited mserve and will start the
                // new version. Elsewhere the new files are in place: restart into them.
                Ok(true) => app.restart(),
                Ok(false) => {}
                Err(err) => eprintln!("[Updater] Rescue update failed: {err}"),
            }
            tokio::time::sleep(RETRY_INTERVAL).await;
        }
    });
}

/// Installs the newest release if it is newer than this one. `Ok(false)`: nothing newer.
async fn install_newer_release(app: &tauri::AppHandle) -> Result<bool, String> {
    let updater = app.updater().map_err(|err| err.to_string())?;
    let Some(update) = updater.check().await.map_err(|err| err.to_string())? else {
        return Ok(false);
    };
    eprintln!(
        "[Updater] The interface never started, so installing {} as a rescue update",
        update.version
    );
    let bytes = update
        .download(|_, _| {}, || {})
        .await
        .map_err(|err| err.to_string())?;
    // The installer ends mserve: stop whatever is running first.
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || stop_for_update(&handle))
        .await
        .map_err(|err| err.to_string())??;
    if let Err(err) = update.install(bytes) {
        resume_after_failed_update(app.clone());
        return Err(err.to_string());
    }
    Ok(true)
}
