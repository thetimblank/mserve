use super::super::TelemetryHistoryPoint;
use super::super::support::{clear_statistics, query_range};
use super::run_blocking;
use tauri::Manager;

/// Returns bucket-averaged telemetry history for the Statistics tab and the
/// dashboard. `from_ts`/`to_ts` are unix epoch milliseconds.
#[tauri::command]
pub(in crate::app) fn get_server_telemetry_history(
    server_id: String,
    from_ts: i64,
    to_ts: i64,
    max_points: usize,
) -> Result<Vec<TelemetryHistoryPoint>, String> {
    Ok(query_range(&server_id, from_ts, to_ts, max_points.max(1)))
}

/// Deletes the statistics of every server, for "Clear all data".
#[tauri::command]
pub(in crate::app) async fn clear_server_statistics(app: tauri::AppHandle) -> Result<(), String> {
    let data_dir = app.path().app_data_dir().map_err(|err| err.to_string())?;
    run_blocking(move || clear_statistics(&data_dir.join("telemetry.db"))).await
}
