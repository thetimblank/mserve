//! BungeeCord, from its Jenkins CI.

use super::http_cache::{LIST_CACHE_TTL_SECS, fetch_cached};
use crate::app::{ProviderVersionEntry, ResolvedProvider};

const BUNGEE_LATEST_BUILD: &str =
    "https://ci.md-5.net/job/BungeeCord/lastSuccessfulBuild/buildNumber";
const BUNGEE_ARTIFACT: &str = "https://ci.md-5.net/job/BungeeCord/lastSuccessfulBuild/artifact/bootstrap/target/BungeeCord.jar";

/// BungeeCord publishes only a single rolling "latest" build (no per-version
/// history), so the picker gets one entry. This never touches the network — the
/// build number is resolved lazily on download.
pub(super) fn bungee_list_entries() -> Vec<ProviderVersionEntry> {
    vec![ProviderVersionEntry {
        provider: "bungeecord".to_string(),
        tab: "proxies".to_string(),
        version: "latest".to_string(),
        minecraft_version: "proxy".to_string(),
        stability: "stable".to_string(),
    }]
}

pub(super) fn resolve_bungeecord(
    client: &reqwest::blocking::Client,
) -> Result<ResolvedProvider, String> {
    // Best-effort: label the jar with its Jenkins build number so the update
    // checker can spot a newer build later. Falls back to "latest" offline.
    let build = fetch_cached(
        client,
        BUNGEE_LATEST_BUILD,
        "bungeecord-build.txt",
        LIST_CACHE_TTL_SECS,
    )
    .ok()
    .map(|text| text.trim().to_string())
    .filter(|text| !text.is_empty() && text.chars().all(|ch| ch.is_ascii_digit()))
    .unwrap_or_else(|| "latest".to_string());

    Ok(ResolvedProvider {
        name: "bungeecord".to_string(),
        file: "BungeeCord.jar".to_string(),
        download_url: BUNGEE_ARTIFACT.to_string(),
        provider_version: build,
        minecraft_version: "proxy".to_string(),
        jdk_versions: Vec::new(),
        stable: true,
        size_bytes: None,
        sha256: None,
        sha1: None,
        md5: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bungee_list_has_single_rolling_entry() {
        let entries = bungee_list_entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].provider, "bungeecord");
        assert_eq!(entries[0].tab, "proxies");
        assert_eq!(entries[0].version, "latest");
        assert_eq!(entries[0].minecraft_version, "proxy");
    }
}
