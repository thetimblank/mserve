//! Persisted time-series store for telemetry samples (SQLite via rusqlite).
//!
//! Every running server contributes one row per sample. For the history charts
//! (Statistics tab, dashboard) `query_range` returns bucket-averaged points
//! over an interval so a chart can request, say, 200 points across the last 24h
//! without pulling every raw row. A single connection guarded by a Mutex is
//! plenty for this write-light workload.

use super::super::{TelemetryHistoryPoint, TelemetrySample};
use rusqlite::{Connection, params};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

static STORE: OnceLock<Mutex<Connection>> = OnceLock::new();

/// Keep ~30 days of raw samples; older rows are pruned on startup and then
/// hourly, since the app can run in the tray for weeks without restarting.
const RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1000;
const PRUNE_INTERVAL_MS: i64 = 60 * 60 * 1000;

/// Epoch ms of the last retention prune (0 = never).
static LAST_PRUNE_MS: AtomicI64 = AtomicI64::new(0);

/// True (and records `now_ms`) when a retention prune is due.
fn prune_due(last_prune_ms: &AtomicI64, now_ms: i64) -> bool {
    let last = last_prune_ms.load(Ordering::Relaxed);
    now_ms - last >= PRUNE_INTERVAL_MS
        && last_prune_ms
            .compare_exchange(last, now_ms, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
}

/// Opens (and migrates) the telemetry database. Safe to call once at startup.
pub(in crate::app) fn init_telemetry_store(db_path: &Path) -> Result<(), String> {
    if STORE.get().is_some() {
        return Ok(());
    }

    if let Some(parent) = db_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let connection = Connection::open(db_path).map_err(|err| err.to_string())?;
    create_schema(&connection)?;
    let now_ms = chrono::Utc::now().timestamp_millis();
    prune_older_than(&connection, now_ms - RETENTION_MS);
    LAST_PRUNE_MS.store(now_ms, Ordering::Relaxed);

    STORE
        .set(Mutex::new(connection))
        .map_err(|_| "Telemetry store already initialized.".to_string())?;
    Ok(())
}

// Connection-scoped helpers. The SQL logic lives here, taking an explicit
// `&Connection`, so it can be exercised hermetically against an in-memory DB in
// tests without touching the process-wide `STORE` singleton. The public
// functions above/below are thin wrappers that grab the shared connection.

/// Creates the samples table + index if they don't exist, then applies
/// incremental column migrations for databases created by older versions.
fn create_schema(connection: &Connection) -> Result<(), String> {
    connection
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS telemetry_samples (
                server_id TEXT NOT NULL,
                ts INTEGER NOT NULL,
                online INTEGER NOT NULL,
                players_online INTEGER,
                players_max INTEGER,
                tps REAL,
                ram_bytes INTEGER,
                ram_pct REAL,
                cpu_pct REAL
            );
            CREATE INDEX IF NOT EXISTS idx_samples_server_ts
                ON telemetry_samples (server_id, ts);",
        )
        .map_err(|err| err.to_string())?;

    // `sleeping` distinguishes sleep-mode buckets from plain offline. Added
    // after the initial release, so `ADD COLUMN` may fail with "duplicate
    // column" on an already-migrated DB — that's expected and ignored.
    let _ = connection.execute(
        "ALTER TABLE telemetry_samples ADD COLUMN sleeping INTEGER NOT NULL DEFAULT 0",
        [],
    );
    Ok(())
}

/// Deletes samples older than `cutoff` (epoch ms). Best-effort.
fn prune_older_than(connection: &Connection, cutoff: i64) {
    let _ = connection.execute(
        "DELETE FROM telemetry_samples WHERE ts < ?1",
        params![cutoff],
    );
}

/// Deletes every sample, then rebuilds the file so the space is given back and no
/// deleted row stays readable in it.
fn delete_all_samples(connection: &Connection) -> Result<(), String> {
    connection
        .execute_batch("DELETE FROM telemetry_samples; VACUUM;")
        .map_err(|err| err.to_string())
}

/// Empties `store`, or deletes the file at `db_path` when the store never opened
/// (a damaged file, say): no connection holds it then.
fn clear_store(store: Option<&Mutex<Connection>>, db_path: &Path) -> Result<(), String> {
    let Some(lock) = store else {
        return match std::fs::remove_file(db_path) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.to_string()),
            _ => Ok(()),
        };
    };
    let connection = lock.lock().unwrap_or_else(PoisonError::into_inner);
    delete_all_samples(&connection)
}

/// Appends one sample for a server into `connection`. Best-effort.
fn write_sample(connection: &Connection, server_id: &str, sample: &TelemetrySample) {
    let _ = connection.execute(
        "INSERT INTO telemetry_samples
            (server_id, ts, online, sleeping, players_online, players_max, tps, ram_bytes, ram_pct, cpu_pct)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            server_id,
            sample.timestamp,
            i64::from(sample.online),
            i64::from(sample.sleeping),
            sample.players_online,
            sample.players_max,
            sample.tps,
            sample.ram_bytes.map(|bytes| bytes as i64),
            sample.ram_used,
            sample.cpu_used,
        ],
    );
}

/// Returns the earliest sample timestamp recorded for `server_id`, or `None`
/// if the server has no samples yet.
fn first_sample_ts(connection: &Connection, server_id: &str) -> Option<i64> {
    connection
        .query_row(
            "SELECT MIN(ts) FROM telemetry_samples WHERE server_id = ?1",
            params![server_id],
            |row| row.get::<_, Option<i64>>(0),
        )
        .ok()
        .flatten()
}

/// Bucket-averaged history points over `[from_ts, to_ts]` from `connection`.
///
/// Every bucket slot between the server's first known sample and `to_ts` is
/// represented in the output. Slots with no recorded samples are synthesized
/// as `online: false` so the availability chart shows downtime gaps instead of
/// simply omitting them.
fn read_range(
    connection: &Connection,
    server_id: &str,
    from_ts: i64,
    to_ts: i64,
    max_points: usize,
) -> Vec<TelemetryHistoryPoint> {
    let span = (to_ts - from_ts).max(1);
    let bucket_count = max_points.max(1) as i64;
    let bucket_size = (span / bucket_count).max(1);

    let Ok(mut statement) = connection.prepare(
        "SELECT (ts / ?1) * ?1 AS bucket,
                AVG(CASE WHEN online != 0 THEN 1.0 ELSE 0.0 END),
                AVG(CASE WHEN sleeping != 0 THEN 1.0 ELSE 0.0 END),
                AVG(players_online),
                AVG(tps),
                AVG(ram_bytes),
                AVG(ram_pct),
                AVG(cpu_pct)
         FROM telemetry_samples
         WHERE server_id = ?2 AND ts >= ?3 AND ts <= ?4
         GROUP BY bucket
         ORDER BY bucket ASC",
    ) else {
        return Vec::new();
    };

    let real_points: HashMap<i64, TelemetryHistoryPoint> =
        match statement.query_map(params![bucket_size, server_id, from_ts, to_ts], |row| {
            let online_avg: f64 = row.get::<_, Option<f64>>(1)?.unwrap_or(0.0);
            let sleeping_avg: f64 = row.get::<_, Option<f64>>(2)?.unwrap_or(0.0);
            // Classify the bucket by its dominant state. online/sleeping/offline
            // are mutually exclusive per sample, so the three averages sum to 1;
            // pick the largest, preferring online > sleeping > offline on ties.
            let offline_avg = (1.0 - online_avg - sleeping_avg).max(0.0);
            let online = online_avg >= sleeping_avg && online_avg >= offline_avg;
            let sleeping = !online && sleeping_avg >= offline_avg;
            Ok(TelemetryHistoryPoint {
                timestamp: row.get::<_, i64>(0)?,
                online,
                sleeping,
                players_online: row
                    .get::<_, Option<f64>>(3)?
                    .map(|value| value.round() as u32),
                tps: row.get::<_, Option<f64>>(4)?,
                ram_bytes: row.get::<_, Option<f64>>(5)?.map(|value| value as u64),
                ram_used: row.get::<_, Option<f64>>(6)?,
                cpu_used: row.get::<_, Option<f64>>(7)?,
            })
        }) {
            Ok(iterator) => iterator
                .filter_map(Result::ok)
                .map(|p| (p.timestamp, p))
                .collect(),
            Err(_) => return Vec::new(),
        };

    // Don't synthesize offline buckets for time before mserve first saw this
    // server. If that predates the query window we fill from `from_ts`.
    let Some(first_ts) = first_sample_ts(connection, server_id) else {
        return Vec::new();
    };
    let fill_from = first_ts.max(from_ts);
    let fill_start = (fill_from / bucket_size) * bucket_size;

    let mut result = Vec::new();
    let mut bucket = fill_start;
    while bucket < to_ts {
        if let Some(point) = real_points.get(&bucket) {
            result.push(point.clone());
        } else {
            result.push(TelemetryHistoryPoint {
                timestamp: bucket,
                online: false,
                sleeping: false,
                players_online: None,
                tps: None,
                ram_bytes: None,
                ram_used: None,
                cpu_used: None,
            });
        }
        bucket += bucket_size;
    }

    result
}

/// Appends one sample for a server. No-ops silently if the store is unavailable
/// or the server has no stable id yet (telemetry must never break the runtime).
pub(in crate::app) fn insert_sample(server_id: &str, sample: &TelemetrySample) {
    if server_id.trim().is_empty() {
        return;
    }
    let Some(lock) = STORE.get() else {
        return;
    };
    let Ok(connection) = lock.lock() else {
        return;
    };
    write_sample(&connection, server_id, sample);

    let now_ms = chrono::Utc::now().timestamp_millis();
    if prune_due(&LAST_PRUNE_MS, now_ms) {
        prune_older_than(&connection, now_ms - RETENTION_MS);
    }
}

/// Deletes the statistics of every server ("Clear all data"). The store stays open,
/// so later samples are recorded as before.
pub(in crate::app) fn clear_statistics(db_path: &Path) -> Result<(), String> {
    clear_store(STORE.get(), db_path)
}

/// Returns bucket-averaged history points over `[from_ts, to_ts]`, at most
/// roughly `max_points` of them. Used by the history charts.
pub(in crate::app) fn query_range(
    server_id: &str,
    from_ts: i64,
    to_ts: i64,
    max_points: usize,
) -> Vec<TelemetryHistoryPoint> {
    let Some(lock) = STORE.get() else {
        return Vec::new();
    };
    let Ok(connection) = lock.lock() else {
        return Vec::new();
    };
    read_range(&connection, server_id, from_ts, to_ts, max_points)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(ts: i64, online: bool, players: Option<u32>, tps: Option<f64>) -> TelemetrySample {
        TelemetrySample {
            timestamp: ts,
            online,
            players_online: players,
            tps,
            ram_bytes: Some(1_000_000),
            ram_used: Some(50.0),
            cpu_used: Some(10.0),
            ..Default::default()
        }
    }

    fn in_memory() -> Connection {
        let connection = Connection::open_in_memory().expect("open in-memory db");
        create_schema(&connection).expect("create schema");
        connection
    }

    #[test]
    fn bucket_averages_samples_within_a_bucket() {
        let db = in_memory();
        // Two samples close together (same bucket) with players 10 and 20 average
        // to 15; TPS 20.0 and 18.0 average to 19.0.
        write_sample(&db, "srv", &sample(1_000, true, Some(10), Some(20.0)));
        write_sample(&db, "srv", &sample(1_100, true, Some(20), Some(18.0)));

        let points = read_range(&db, "srv", 0, 2_000, 1);
        assert_eq!(points.len(), 1);
        assert_eq!(points[0].players_online, Some(15));
        assert!((points[0].tps.unwrap() - 19.0).abs() < 1e-9);
        assert!(points[0].online);
    }

    #[test]
    fn separate_buckets_are_returned_in_order() {
        let db = in_memory();
        write_sample(&db, "srv", &sample(0, true, Some(5), Some(20.0)));
        // Use 9_000 (not 10_000) so neither sample sits exactly on the to_ts boundary.
        write_sample(&db, "srv", &sample(9_000, true, Some(7), Some(19.0)));

        // Wide span + several buckets; gap-filling fills the offline slots in between.
        let points = read_range(&db, "srv", 0, 10_000, 10);
        // 10 buckets total (0..9000 step 1000); first and last are real.
        assert_eq!(points.len(), 10);
        for w in points.windows(2) {
            assert!(w[0].timestamp < w[1].timestamp);
        }
        assert!(points.first().unwrap().online);
        assert!(points.last().unwrap().online);
    }

    #[test]
    fn online_bucket_is_majority_vote() {
        let db = in_memory();
        // Two online + one offline in one bucket -> AVG 0.66 -> online.
        write_sample(&db, "srv", &sample(1, true, None, None));
        write_sample(&db, "srv", &sample(2, true, None, None));
        write_sample(&db, "srv", &sample(3, false, None, None));
        let points = read_range(&db, "srv", 0, 100, 1);
        assert_eq!(points.len(), 1);
        assert!(points[0].online);
    }

    #[test]
    fn query_filters_by_server_id() {
        let db = in_memory();
        write_sample(&db, "a", &sample(1, true, Some(1), None));
        write_sample(&db, "b", &sample(2, true, Some(99), None));
        let points = read_range(&db, "a", 0, 100, 10);
        // Gap-filling produces multiple buckets; none should carry server "b"'s data.
        assert!(!points.is_empty());
        assert!(!points.iter().any(|p| p.players_online == Some(99)));
        assert_eq!(points[0].players_online, Some(1));
    }

    #[test]
    fn prune_removes_only_old_rows() {
        let db = in_memory();
        write_sample(&db, "srv", &sample(100, true, None, None));
        write_sample(&db, "srv", &sample(5_000, true, None, None));
        prune_older_than(&db, 1_000);
        let points = read_range(&db, "srv", 0, 10_000, 10);
        // After pruning, first_ts = 5_000. Gap-filling starts there and runs to
        // to_ts=10_000, producing several buckets. The pruned row must not appear.
        assert!(!points.is_empty());
        assert!(!points.iter().any(|p| p.timestamp < 5_000));
        let first = &points[0];
        assert_eq!(first.timestamp, 5_000);
        assert!(first.online);
    }

    #[test]
    fn clearing_empties_and_shrinks_the_file_and_keeps_recording() {
        // BUG-119
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("telemetry.db");
        let db = Connection::open(&path).expect("open db");
        create_schema(&db).expect("create schema");
        for ts in 0..2_000 {
            write_sample(&db, "srv", &sample(ts, true, Some(1), Some(20.0)));
        }
        let size_before = std::fs::metadata(&path).expect("metadata").len();
        let store = Mutex::new(db);

        clear_store(Some(&store), &path).expect("clear");

        let db = store.lock().expect("lock");
        assert!(read_range(&db, "srv", 0, 10_000, 10).is_empty());
        assert!(std::fs::metadata(&path).expect("metadata").len() < size_before);
        write_sample(&db, "srv", &sample(5_000, true, Some(2), None));
        assert_eq!(first_sample_ts(&db, "srv"), Some(5_000));
    }

    #[test]
    fn clearing_deletes_the_file_of_a_store_that_never_opened() {
        // BUG-119
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("telemetry.db");
        std::fs::write(&path, b"not a database").expect("write");

        clear_store(None, &path).expect("clear");
        assert!(!path.exists());
        clear_store(None, &path).expect("clearing again is fine");
    }

    #[test]
    fn prune_is_due_hourly_and_only_once_per_interval() {
        // Regression: retention used to run only at startup.
        let last = AtomicI64::new(0);
        let start = 10 * PRUNE_INTERVAL_MS;
        assert!(prune_due(&last, start));
        assert!(!prune_due(&last, start + 1_000));
        assert!(!prune_due(&last, start + PRUNE_INTERVAL_MS - 1));
        assert!(prune_due(&last, start + PRUNE_INTERVAL_MS));
    }

    #[test]
    fn empty_range_yields_no_points() {
        let db = in_memory();
        assert!(read_range(&db, "srv", 0, 1000, 10).is_empty());
    }

    #[test]
    fn gaps_after_first_sample_are_synthesized_offline() {
        let db = in_memory();
        // One online sample at t=0, nothing after. Querying [0, 20_000] with 2
        // buckets (size 10_000) should return: bucket 0 = online, bucket 10_000 = offline.
        write_sample(&db, "srv", &sample(0, true, Some(5), Some(20.0)));

        let points = read_range(&db, "srv", 0, 20_000, 2);
        assert_eq!(points.len(), 2);
        assert!(points[0].online);
        assert!(!points[1].online);
        assert_eq!(points[1].players_online, None);
    }

    #[test]
    fn gaps_before_first_sample_are_not_synthesized() {
        let db = in_memory();
        // First sample at t=10_000. Querying [0, 20_000] with 2 buckets (size 10_000).
        // Only bucket 10_000 (real data) should be returned — bucket 0 predates the
        // server's first sample and must not appear as a synthetic offline point.
        write_sample(&db, "srv", &sample(10_000, true, Some(3), None));

        let points = read_range(&db, "srv", 0, 20_000, 2);
        assert_eq!(points.len(), 1);
        assert_eq!(points[0].timestamp, 10_000);
        assert!(points[0].online);
    }

    fn sleeping_sample(ts: i64) -> TelemetrySample {
        TelemetrySample {
            timestamp: ts,
            online: false,
            sleeping: true,
            ..Default::default()
        }
    }

    #[test]
    fn sleeping_buckets_read_as_sleeping_not_offline() {
        let db = in_memory();
        // Online at t=0, sleeping at t=10_000, nothing (true offline) at t=20_000.
        write_sample(&db, "srv", &sample(0, true, Some(1), None));
        write_sample(&db, "srv", &sleeping_sample(10_000));

        let points = read_range(&db, "srv", 0, 30_000, 3);
        assert_eq!(points.len(), 3);
        assert!(points[0].online && !points[0].sleeping);
        assert!(!points[1].online && points[1].sleeping);
        // Synthesized gap: neither online nor sleeping.
        assert!(!points[2].online && !points[2].sleeping);
    }

    #[test]
    fn gap_in_middle_is_synthesized_offline() {
        let db = in_memory();
        // Online at t=0, offline gap at t=10_000, back online at t=20_000.
        write_sample(&db, "srv", &sample(0, true, Some(1), None));
        write_sample(&db, "srv", &sample(20_000, true, Some(2), None));

        let points = read_range(&db, "srv", 0, 30_000, 3);
        assert_eq!(points.len(), 3);
        assert!(points[0].online);
        assert!(!points[1].online); // synthesized gap
        assert!(points[2].online);
    }
}
