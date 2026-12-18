//! Purpur, from the PurpurMC API.

use super::forge::normalized_hex;
use super::http_cache::{LIST_CACHE_TTL_SECS, fetch_cached, fetch_text};
use super::version_is_unstable;
use crate::app::{ProviderVersionEntry, ResolvedProvider};
use serde::Deserialize;

// Purpur is a Paper fork, so it is plugin-kind and reports TPS through `/tps`.
const PURPUR_BASE: &str = "https://api.purpurmc.org/v2/purpur";

#[derive(Deserialize)]
struct PurpurProjectResponse {
    /// Oldest-first list of supported Minecraft versions (e.g. "1.21.8").
    versions: Vec<String>,
}

#[derive(Deserialize)]
struct PurpurVersionResponse {
    builds: PurpurBuilds,
}

#[derive(Deserialize)]
struct PurpurBuilds {
    latest: String,
}

#[derive(Deserialize)]
struct PurpurBuildResponse {
    /// The jar's MD5: an integrity check, not a security guarantee.
    #[serde(default)]
    md5: Option<String>,
}

pub(super) fn purpur_list_entries(
    client: &reqwest::blocking::Client,
    include_unstable: bool,
) -> Result<Vec<ProviderVersionEntry>, String> {
    let text = fetch_cached(client, PURPUR_BASE, "purpur.json", LIST_CACHE_TTL_SECS)?;
    let response: PurpurProjectResponse =
        serde_json::from_str(&text).map_err(|err| err.to_string())?;

    let mut entries = Vec::new();
    // The API lists versions oldest-first; reverse so the picker shows newest
    // Minecraft versions at the top, matching every other provider.
    for version in response.versions.into_iter().rev() {
        let unstable = version_is_unstable(&version);
        if unstable && !include_unstable {
            continue;
        }
        entries.push(ProviderVersionEntry {
            provider: "purpur".to_string(),
            tab: "plugin".to_string(),
            minecraft_version: version.clone(),
            version,
            stability: if unstable { "unstable" } else { "stable" }.to_string(),
        });
    }

    Ok(entries)
}

pub(super) fn resolve_purpur(
    client: &reqwest::blocking::Client,
    version: &str,
) -> Result<ResolvedProvider, String> {
    resolve_purpur_from(client, PURPUR_BASE, version)
}

/// `resolve_purpur` against any API base (tests point it at a local server).
fn resolve_purpur_from(
    client: &reqwest::blocking::Client,
    base: &str,
    version: &str,
) -> Result<ResolvedProvider, String> {
    let text = fetch_text(client, &format!("{base}/{version}"))?;
    let response: PurpurVersionResponse =
        serde_json::from_str(&text).map_err(|err| err.to_string())?;
    let build = response.builds.latest;
    // Best-effort, like Forge's `.sha1`: without it the jar downloads unverified.
    let md5 = fetch_text(client, &format!("{base}/{version}/{build}"))
        .ok()
        .and_then(|text| serde_json::from_str::<PurpurBuildResponse>(&text).ok())
        .and_then(|build| build.md5)
        .and_then(|md5| normalized_hex(&md5, 32));

    Ok(ResolvedProvider {
        name: "purpur".to_string(),
        file: format!("purpur-{version}-{build}.jar"),
        download_url: format!("{base}/{version}/{build}/download"),
        provider_version: build,
        minecraft_version: version.to_string(),
        jdk_versions: Vec::new(),
        stable: !version_is_unstable(version),
        size_bytes: None,
        sha256: None,
        sha1: None,
        md5,
    })
}

#[cfg(test)]
mod tests {
    use super::super::test_http::{loopback_client, serve_http};
    use super::*;

    #[test]
    fn purpur_project_lists_newest_first() {
        // The API returns versions oldest-first; the picker must show newest first.
        let json = r#"{"project":"purpur","versions":["1.20.6","1.21","1.21.8","26.1.2"]}"#;
        let response: PurpurProjectResponse = serde_json::from_str(json).unwrap();
        let ordered: Vec<String> = response.versions.into_iter().rev().collect();
        assert_eq!(ordered.first().unwrap(), "26.1.2");
        assert_eq!(ordered.last().unwrap(), "1.20.6");
    }

    #[test]
    fn purpur_version_exposes_latest_build() {
        let json = r#"{"project":"purpur","version":"1.21.8","builds":{"latest":"2497","all":["2496","2497"]}}"#;
        let response: PurpurVersionResponse = serde_json::from_str(json).unwrap();
        assert_eq!(response.builds.latest, "2497");
    }

    #[test]
    fn resolved_purpur_build_carries_the_published_md5() {
        let base = serve_http(vec![
            (
                "/1.21.8",
                r#"{"project":"purpur","version":"1.21.8","builds":{"latest":"2497","all":["2496","2497"]}}"#,
            ),
            (
                "/1.21.8/2497",
                r#"{"build":"2497","md5":"0F5D5BB1E1B4AE6A1B8A6C2CF3F7E9A1","result":"SUCCESS","version":"1.21.8"}"#,
            ),
        ]);
        let resolved = resolve_purpur_from(&loopback_client(), &base, "1.21.8").unwrap();
        assert_eq!(resolved.provider_version, "2497");
        assert_eq!(
            resolved.md5.as_deref(),
            Some("0f5d5bb1e1b4ae6a1b8a6c2cf3f7e9a1")
        );
    }

    #[test]
    fn resolved_purpur_build_skips_a_missing_or_malformed_md5() {
        let base = serve_http(vec![
            ("/1.21.8", r#"{"builds":{"latest":"2497","all":["2497"]}}"#),
            ("/1.21.8/2497", r#"{"build":"2497","md5":"not-a-hash"}"#),
            ("/1.21.7", r#"{"builds":{"latest":"17","all":["17"]}}"#),
        ]);
        let client = loopback_client();
        let malformed = resolve_purpur_from(&client, &base, "1.21.8").unwrap();
        assert_eq!(malformed.md5, None);
        // No build endpoint at all: the jar still resolves, just unverified.
        let missing = resolve_purpur_from(&client, &base, "1.21.7").unwrap();
        assert_eq!(missing.provider_version, "17");
        assert_eq!(missing.md5, None);
    }
}
