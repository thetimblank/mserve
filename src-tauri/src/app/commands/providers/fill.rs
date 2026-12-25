//! Paper, Folia and Velocity, from the PaperMC Fill API.

use super::http_cache::{LIST_CACHE_TTL_SECS, fetch_cached, fetch_text};
use super::{OrderedMap, version_is_unstable};
use crate::app::{ProviderVersionEntry, ResolvedProvider};
use serde::Deserialize;
use std::collections::BTreeMap;

const FILL_BASE: &str = "https://fill.papermc.io/v3/projects";

#[derive(Deserialize)]
struct FillProjectResponse {
    versions: OrderedMap<Vec<String>>,
}

#[derive(Deserialize)]
struct FillBuild {
    id: u64,
    channel: String,
    downloads: BTreeMap<String, FillDownload>,
}

#[derive(Deserialize)]
struct FillDownload {
    name: String,
    url: String,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    checksums: Option<FillChecksums>,
}

#[derive(Deserialize)]
struct FillChecksums {
    sha256: String,
}

impl FillBuild {
    /// PaperMC marks the builds it recommends `RECOMMENDED`, a step above `STABLE`.
    fn is_stable(&self) -> bool {
        ["STABLE", "RECOMMENDED"]
            .iter()
            .any(|channel| self.channel.eq_ignore_ascii_case(channel))
    }
}

/// The newest build matching the requested stability, else the newest build
/// overall. `builds` are newest-first.
fn pick_build(builds: &[FillBuild], want_stable: bool) -> Option<&FillBuild> {
    builds
        .iter()
        .find(|build| build.is_stable() == want_stable)
        .or_else(|| builds.first())
}

pub(super) fn fill_list_entries(
    client: &reqwest::blocking::Client,
    project: &str,
    tab: &str,
    include_unstable: bool,
) -> Result<Vec<ProviderVersionEntry>, String> {
    let text = fetch_cached(
        client,
        &format!("{FILL_BASE}/{project}"),
        &format!("{project}.json"),
        LIST_CACHE_TTL_SECS,
    )?;
    let response: FillProjectResponse =
        serde_json::from_str(&text).map_err(|err| err.to_string())?;

    let mut entries = Vec::new();
    for (_family, versions) in response.versions.0 {
        for version in versions {
            let unstable = version_is_unstable(&version);
            if unstable && !include_unstable {
                continue;
            }

            let minecraft_version = if project == "velocity" {
                "proxy".to_string()
            } else {
                version.clone()
            };

            entries.push(ProviderVersionEntry {
                provider: project.to_string(),
                tab: tab.to_string(),
                version,
                minecraft_version,
                stability: if unstable { "unstable" } else { "stable" }.to_string(),
            });
        }
    }

    Ok(entries)
}

fn pick_download(build: &FillBuild) -> Result<&FillDownload, String> {
    build
        .downloads
        .get("server:default")
        .or_else(|| build.downloads.values().next())
        .ok_or_else(|| "This build has no downloadable artifact.".to_string())
}

pub(super) fn resolve_fill(
    client: &reqwest::blocking::Client,
    project: &str,
    version: &str,
    stability: Option<&str>,
) -> Result<ResolvedProvider, String> {
    let text = fetch_text(
        client,
        &format!("{FILL_BASE}/{project}/versions/{version}/builds"),
    )?;
    let builds: Vec<FillBuild> = serde_json::from_str(&text).map_err(|err| err.to_string())?;

    let want_stable = stability.is_none_or(|value| {
        value.eq_ignore_ascii_case("stable") || value.eq_ignore_ascii_case("release")
    });

    let chosen = pick_build(&builds, want_stable)
        .ok_or_else(|| format!("No builds are available for {project} {version}."))?;

    let download = pick_download(chosen)?;
    let stable = chosen.is_stable();

    let (provider_version, minecraft_version) = if project == "velocity" {
        (format!("{version}-{}", chosen.id), "proxy".to_string())
    } else {
        (chosen.id.to_string(), version.to_string())
    };

    Ok(ResolvedProvider {
        name: project.to_string(),
        file: download.name.clone(),
        download_url: download.url.clone(),
        provider_version,
        minecraft_version,
        jdk_versions: Vec::new(),
        stable,
        size_bytes: download.size,
        sha256: download.checksums.as_ref().map(|sums| sums.sha256.clone()),
        sha1: None,
        md5: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_versions_object_preserves_document_order() {
        // serde_json would re-sort a BTreeMap; the custom deserializer must keep
        // the server's newest-first family order so the picker shows latest first.
        let json = r#"{"versions": {"1.21": ["1.21.1", "1.21"], "1.20": ["1.20.6"]}}"#;
        let parsed: FillProjectResponse = serde_json::from_str(json).unwrap();
        let families: Vec<&str> = parsed.versions.0.iter().map(|(f, _)| f.as_str()).collect();
        assert_eq!(families, vec!["1.21", "1.20"]);
        assert_eq!(parsed.versions.0[0].1, vec!["1.21.1", "1.21"]);
    }

    #[test]
    fn a_recommended_build_counts_as_stable() {
        // BUG-091
        let builds = |channels: &[&str]| -> Vec<FillBuild> {
            channels
                .iter()
                .enumerate()
                .map(|(index, channel)| FillBuild {
                    id: 100 - index as u64,
                    channel: (*channel).to_string(),
                    downloads: BTreeMap::new(),
                })
                .collect()
        };
        let picked = |channels: &[&str], want_stable: bool| {
            let builds = builds(channels);
            let build = pick_build(&builds, want_stable).unwrap();
            (build.id, build.is_stable())
        };

        assert_eq!(picked(&["RECOMMENDED"], true), (100, true));
        assert_eq!(picked(&["BETA", "RECOMMENDED", "STABLE"], true), (99, true));
        assert_eq!(picked(&["STABLE", "RECOMMENDED"], true), (100, true));
        assert_eq!(picked(&["RECOMMENDED", "BETA"], false), (99, false));
        // Nothing stable yet: the newest build, marked for what it is.
        assert_eq!(picked(&["BETA", "ALPHA"], true), (100, false));
    }

    #[test]
    fn pick_download_prefers_server_default() {
        let json = r#"{
            "id": 196,
            "channel": "STABLE",
            "downloads": {
                "server:default": {"name": "paper-1.20.1-196.jar", "url": "https://x/paper.jar", "size": 123, "checksums": {"sha256": "abc"}},
                "mojang-mappings": {"name": "mappings.txt", "url": "https://x/m.txt"}
            }
        }"#;
        let build: FillBuild = serde_json::from_str(json).unwrap();
        let download = pick_download(&build).unwrap();
        assert_eq!(download.name, "paper-1.20.1-196.jar");
        assert_eq!(download.size, Some(123));
        assert_eq!(download.checksums.as_ref().unwrap().sha256, "abc");
    }

    #[test]
    fn pick_download_falls_back_to_any_artifact() {
        let json = r#"{
            "id": 5,
            "channel": "STABLE",
            "downloads": {"only-one": {"name": "thing.jar", "url": "https://x/thing.jar"}}
        }"#;
        let build: FillBuild = serde_json::from_str(json).unwrap();
        assert_eq!(pick_download(&build).unwrap().name, "thing.jar");
    }

    #[test]
    fn pick_download_errors_when_no_artifacts() {
        let json = r#"{"id": 1, "channel": "STABLE", "downloads": {}}"#;
        let build: FillBuild = serde_json::from_str(json).unwrap();
        assert!(pick_download(&build).is_err());
    }
}
