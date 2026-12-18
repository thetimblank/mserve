//! Vanilla, from the Mojang version manifest.

use super::http_cache::{
    LIST_CACHE_TTL_SECS, fetch_cached, fetch_text, read_cache_any, write_cache,
};
use crate::app::{ProviderVersionEntry, ResolvedProvider};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const MOJANG_MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const VANILLA_RESOLVED_CACHE: &str = "vanilla-resolved.json";
const MAX_RESOLVE_WORKERS: usize = 16;

#[derive(Deserialize)]
struct MojangManifest {
    versions: Vec<MojangVersion>,
}

#[derive(Deserialize, Clone)]
struct MojangVersion {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    url: String,
}

#[derive(Deserialize)]
struct MojangVersionDetail {
    #[serde(default)]
    downloads: Option<MojangDownloads>,
    #[serde(rename = "javaVersion", default)]
    java_version: Option<MojangJava>,
}

#[derive(Deserialize)]
struct MojangDownloads {
    #[serde(default)]
    server: Option<MojangServerDownload>,
}

#[derive(Deserialize)]
struct MojangServerDownload {
    url: String,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    sha1: Option<String>,
}

#[derive(Deserialize)]
struct MojangJava {
    #[serde(rename = "majorVersion")]
    major_version: u32,
}

/// Immutable, permanently cached resolution of a single vanilla version.
#[derive(Serialize, Deserialize, Clone)]
struct VanillaResolved {
    has_jar: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    size: Option<u64>,
    /// Absent in cache entries written before mserve captured it.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    sha1: Option<String>,
    #[serde(default)]
    java_major: u32,
    #[serde(rename = "type")]
    kind: String,
}

fn load_vanilla_resolved() -> BTreeMap<String, VanillaResolved> {
    read_cache_any(VANILLA_RESOLVED_CACHE)
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Merges freshly resolved entries into the on-disk cache. The read-merge-write
/// is serialized so concurrent resolves don't drop each other's entries.
fn save_vanilla_resolved(new_entries: impl IntoIterator<Item = (String, VanillaResolved)>) {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut map = load_vanilla_resolved();
    map.extend(new_entries);
    if let Ok(text) = serde_json::to_string(&map) {
        write_cache(VANILLA_RESOLVED_CACHE, &text);
    }
}

/// Fetches a single version's metadata. Returns `None` on network/parse failure
/// so the caller never caches a transient error as a permanent "no jar".
fn resolve_one_vanilla(
    client: &reqwest::blocking::Client,
    version: &MojangVersion,
) -> Option<VanillaResolved> {
    let text = fetch_text(client, &version.url).ok()?;
    let detail: MojangVersionDetail = serde_json::from_str(&text).ok()?;
    let server = detail.downloads.and_then(|downloads| downloads.server);

    Some(match server {
        Some(server) => VanillaResolved {
            has_jar: true,
            url: Some(server.url),
            size: server.size,
            sha1: server.sha1,
            java_major: detail.java_version.map_or(0, |java| java.major_version),
            kind: version.kind.clone(),
        },
        None => VanillaResolved {
            has_jar: false,
            url: None,
            size: None,
            sha1: None,
            java_major: 0,
            kind: version.kind.clone(),
        },
    })
}

fn resolve_many_vanilla(
    client: &reqwest::blocking::Client,
    items: Vec<MojangVersion>,
) -> Vec<(String, VanillaResolved)> {
    if items.is_empty() {
        return Vec::new();
    }

    let queue = Arc::new(Mutex::new(items));
    let results = Arc::new(Mutex::new(Vec::new()));
    let worker_count = MAX_RESOLVE_WORKERS
        .min(queue.lock().map_or(1, |q| q.len()))
        .max(1);

    let mut handles = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        let queue = Arc::clone(&queue);
        let results = Arc::clone(&results);
        let client = client.clone();
        handles.push(std::thread::spawn(move || {
            loop {
                let next = {
                    let Ok(mut guard) = queue.lock() else {
                        break;
                    };
                    guard.pop()
                };
                let Some(version) = next else {
                    break;
                };
                if let Some(resolved) = resolve_one_vanilla(&client, &version)
                    && let Ok(mut guard) = results.lock()
                {
                    guard.push((version.id.clone(), resolved));
                }
            }
        }));
    }

    for handle in handles {
        let _ = handle.join();
    }

    Arc::try_unwrap(results)
        .ok()
        .and_then(|mutex| mutex.into_inner().ok())
        .unwrap_or_default()
}

pub(super) fn vanilla_list_entries(
    client: &reqwest::blocking::Client,
    include_unstable: bool,
) -> Result<Vec<ProviderVersionEntry>, String> {
    let manifest_text = fetch_cached(
        client,
        MOJANG_MANIFEST,
        "vanilla-manifest.json",
        LIST_CACHE_TTL_SECS,
    )?;
    let manifest: MojangManifest =
        serde_json::from_str(&manifest_text).map_err(|err| err.to_string())?;

    // Releases by default; snapshots only when explicitly requested (their
    // per-version resolution is the expensive part).
    let wanted: Vec<&MojangVersion> = manifest
        .versions
        .iter()
        .filter(|version| {
            version.kind == "release" || (include_unstable && version.kind == "snapshot")
        })
        .collect();

    let mut resolved = load_vanilla_resolved();
    let pending: Vec<MojangVersion> = wanted
        .iter()
        .filter(|version| !resolved.contains_key(&version.id))
        .map(|version| (*version).clone())
        .collect();

    if !pending.is_empty() {
        let fresh = resolve_many_vanilla(client, pending);
        resolved.extend(fresh.iter().cloned());
        save_vanilla_resolved(fresh);
    }

    let mut entries = Vec::new();
    for version in wanted {
        let Some(entry) = resolved.get(&version.id) else {
            continue;
        };
        if !entry.has_jar {
            continue;
        }
        entries.push(ProviderVersionEntry {
            provider: "vanilla".to_string(),
            tab: "vanilla".to_string(),
            version: version.id.clone(),
            minecraft_version: version.id.clone(),
            stability: version.kind.clone(),
        });
    }

    Ok(entries)
}

pub(in crate::app) fn resolve_vanilla(
    client: &reqwest::blocking::Client,
    version: &str,
) -> Result<ResolvedProvider, String> {
    let resolved = load_vanilla_resolved();

    let entry = match resolved.get(version) {
        Some(entry) if entry.has_jar && entry.sha1.is_some() => entry.clone(),
        _ => {
            let manifest_text = fetch_cached(
                client,
                MOJANG_MANIFEST,
                "vanilla-manifest.json",
                LIST_CACHE_TTL_SECS,
            )?;
            let manifest: MojangManifest =
                serde_json::from_str(&manifest_text).map_err(|err| err.to_string())?;
            let mojang_version = manifest
                .versions
                .iter()
                .find(|candidate| candidate.id == version)
                .ok_or_else(|| format!("Unknown Minecraft version: {version}."))?;

            let resolved_entry = resolve_one_vanilla(client, mojang_version)
                .ok_or_else(|| format!("Failed to resolve metadata for Minecraft {version}."))?;
            save_vanilla_resolved([(version.to_string(), resolved_entry.clone())]);
            resolved_entry
        }
    };

    if !entry.has_jar {
        return Err(format!(
            "Minecraft {version} has no downloadable server jar."
        ));
    }

    let download_url = entry
        .url
        .clone()
        .ok_or_else(|| format!("Minecraft {version} is missing a download URL."))?;

    Ok(ResolvedProvider {
        name: "vanilla".to_string(),
        file: format!("vanilla-{version}.jar"),
        download_url,
        provider_version: entry.kind.clone(),
        minecraft_version: version.to_string(),
        jdk_versions: if entry.java_major > 0 {
            vec![entry.java_major]
        } else {
            vec![21]
        },
        stable: entry.kind == "release",
        size_bytes: entry.size,
        sha256: None,
        sha1: entry.sha1,
        md5: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mojang_manifest_deserializes() {
        let json = r#"{"latest":{"release":"1.21"},"versions":[
            {"id":"1.21","type":"release","url":"https://x/1.21.json"},
            {"id":"23w13a","type":"snapshot","url":"https://x/snap.json"}
        ]}"#;
        let manifest: MojangManifest = serde_json::from_str(json).unwrap();
        assert_eq!(manifest.versions.len(), 2);
        assert_eq!(manifest.versions[0].id, "1.21");
    }
}
