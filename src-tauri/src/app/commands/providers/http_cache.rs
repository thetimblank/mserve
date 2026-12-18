//! Provider API requests, with an on-disk cache for the slow-changing lists.

use crate::app::support::scratch_dir;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

pub(super) const LIST_CACHE_TTL_SECS: u64 = 60 * 60; // 1 hour
/// Timeout for metadata/API lookups (not file downloads).
pub(in crate::app) const API_TIMEOUT: Duration = Duration::from_secs(30);

pub(in crate::app) fn fetch_text(
    client: &reqwest::blocking::Client,
    url: &str,
) -> Result<String, String> {
    let response = client.get(url).send().map_err(|err| err.to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "Request to {url} failed with HTTP status {}.",
            response.status().as_u16()
        ));
    }
    response.text().map_err(|err| err.to_string())
}

fn cache_path(name: &str) -> Option<PathBuf> {
    scratch_dir("provider-cache").ok().map(|dir| dir.join(name))
}

fn read_cache_fresh(name: &str, ttl_secs: u64) -> Option<String> {
    let path = cache_path(name)?;
    let modified = fs::metadata(&path).ok()?.modified().ok()?;
    let age = SystemTime::now().duration_since(modified).ok()?;
    if age.as_secs() > ttl_secs {
        return None;
    }
    fs::read_to_string(&path).ok()
}

pub(super) fn read_cache_any(name: &str) -> Option<String> {
    fs::read_to_string(cache_path(name)?).ok()
}

/// Writes via a uniquely named temp file + rename so a concurrent reader never
/// sees a half-written cache entry and concurrent writers don't share a file.
pub(super) fn write_cache(name: &str, contents: &str) {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let Some(path) = cache_path(name) else {
        return;
    };
    let temp_path = path.with_extension(format!(
        "{}-{}.tmp",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    if fs::write(&temp_path, contents).is_ok() && fs::rename(&temp_path, &path).is_err() {
        let _ = fs::remove_file(&temp_path);
    }
}

/// Returns a fresh cache hit, otherwise fetches and re-caches. If the network
/// fetch fails, falls back to a stale cache entry (offline robustness).
pub(in crate::app) fn fetch_cached(
    client: &reqwest::blocking::Client,
    url: &str,
    cache_name: &str,
    ttl_secs: u64,
) -> Result<String, String> {
    if let Some(fresh) = read_cache_fresh(cache_name, ttl_secs) {
        return Ok(fresh);
    }

    match fetch_text(client, url) {
        Ok(text) => {
            write_cache(cache_name, &text);
            Ok(text)
        }
        Err(err) => read_cache_any(cache_name).ok_or(err),
    }
}
