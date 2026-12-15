use super::super::support::{http_client, scratch_dir};
use super::super::{
    ListProviderVersionsPayload, ProviderVersionEntry, ResolveProviderVersionPayload,
    ResolvedProvider,
};
use super::run_blocking;
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

const FILL_BASE: &str = "https://fill.papermc.io/v3/projects";
const MOJANG_MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const LIST_CACHE_TTL_SECS: u64 = 60 * 60; // 1 hour
const VANILLA_RESOLVED_CACHE: &str = "vanilla-resolved.json";
const MAX_RESOLVE_WORKERS: usize = 16;
/// Timeout for metadata/API lookups (not file downloads).
pub(in crate::app) const API_TIMEOUT: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------------------
// HTTP helpers
// ---------------------------------------------------------------------------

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

// ---------------------------------------------------------------------------
// Disk cache
// ---------------------------------------------------------------------------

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

fn read_cache_any(name: &str) -> Option<String> {
    fs::read_to_string(cache_path(name)?).ok()
}

/// Writes via a uniquely named temp file + rename so a concurrent reader never
/// sees a half-written cache entry and concurrent writers don't share a file.
fn write_cache(name: &str, contents: &str) {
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

// ---------------------------------------------------------------------------
// PaperMC Fill v3 (paper / folia / velocity)
// ---------------------------------------------------------------------------

/// A JSON object kept in document order, instead of letting `serde_json`'s
/// `BTreeMap` re-sort the keys (the Fill `versions` object lists families
/// newest-first; Forge's promotions list Minecraft versions oldest-first).
struct OrderedMap<V>(Vec<(String, V)>);

impl<'de, V: Deserialize<'de>> Deserialize<'de> for OrderedMap<V> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct OrderedVisitor<V>(std::marker::PhantomData<V>);

        impl<'de, V: Deserialize<'de>> Visitor<'de> for OrderedVisitor<V> {
            type Value = OrderedMap<V>;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<M>(self, mut access: M) -> Result<Self::Value, M::Error>
            where
                M: MapAccess<'de>,
            {
                let mut entries = Vec::new();
                while let Some(entry) = access.next_entry::<String, V>()? {
                    entries.push(entry);
                }
                Ok(OrderedMap(entries))
            }
        }

        deserializer.deserialize_map(OrderedVisitor(std::marker::PhantomData))
    }
}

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

/// A version string is treated as unstable when it carries a pre-release marker.
fn version_is_unstable(version: &str) -> bool {
    let lowered = version.to_lowercase();
    [
        "snapshot",
        "-rc",
        "rc-",
        "-pre",
        "pre-",
        "-exp",
        "experimental",
        "beta",
        "alpha",
    ]
    .iter()
    .any(|marker| lowered.contains(marker))
}

fn fill_list_entries(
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

fn resolve_fill(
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

    // Builds are newest-first. Prefer the newest build matching the requested
    // stability; fall back to the newest build overall.
    let chosen = builds
        .iter()
        .find(|build| build.channel.eq_ignore_ascii_case("STABLE") == want_stable)
        .or_else(|| builds.first())
        .ok_or_else(|| format!("No builds are available for {project} {version}."))?;

    let download = pick_download(chosen)?;
    let stable = chosen.channel.eq_ignore_ascii_case("STABLE");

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

// ---------------------------------------------------------------------------
// Mojang vanilla
// ---------------------------------------------------------------------------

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

fn vanilla_list_entries(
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

// ---------------------------------------------------------------------------
// Fabric (meta.fabricmc.net)
// ---------------------------------------------------------------------------

const FABRIC_META: &str = "https://meta.fabricmc.net/v2";

#[derive(Deserialize, Clone)]
struct FabricGameVersion {
    version: String,
    stable: bool,
}

#[derive(Deserialize)]
struct FabricLoaderEntry {
    loader: FabricVersionInfo,
}

#[derive(Deserialize, Clone)]
struct FabricVersionInfo {
    version: String,
    stable: bool,
}

fn fabric_game_versions(
    client: &reqwest::blocking::Client,
) -> Result<Vec<FabricGameVersion>, String> {
    let text = fetch_cached(
        client,
        &format!("{FABRIC_META}/versions/game"),
        "fabric-game-versions.json",
        LIST_CACHE_TTL_SECS,
    )?;
    serde_json::from_str(&text).map_err(|err| err.to_string())
}

fn fabric_list_entries(
    client: &reqwest::blocking::Client,
    include_unstable: bool,
) -> Result<Vec<ProviderVersionEntry>, String> {
    let versions = fabric_game_versions(client)?;
    Ok(versions
        .into_iter()
        .filter(|version| version.stable || include_unstable)
        .map(|version| ProviderVersionEntry {
            provider: "fabric".to_string(),
            tab: "modded".to_string(),
            minecraft_version: version.version.clone(),
            version: version.version,
            stability: if version.stable { "stable" } else { "unstable" }.to_string(),
        })
        .collect())
}

/// Picks the newest stable entry (the lists are newest-first), falling back to
/// the newest entry overall when nothing is marked stable.
fn pick_stable_fabric_version(entries: &[FabricVersionInfo]) -> Option<&FabricVersionInfo> {
    entries
        .iter()
        .find(|entry| entry.stable)
        .or_else(|| entries.first())
}

/// The newest stable Fabric installer version (shared with the modpack installer).
pub(in crate::app) fn latest_fabric_installer(
    client: &reqwest::blocking::Client,
) -> Result<String, String> {
    let installers_text = fetch_cached(
        client,
        &format!("{FABRIC_META}/versions/installer"),
        "fabric-installer-versions.json",
        LIST_CACHE_TTL_SECS,
    )?;
    let installers: Vec<FabricVersionInfo> =
        serde_json::from_str(&installers_text).map_err(|err| err.to_string())?;
    pick_stable_fabric_version(&installers)
        .map(|installer| installer.version.clone())
        .ok_or_else(|| "No Fabric installer version is available.".to_string())
}

/// File name and download URL of the Fabric server launcher for a Minecraft +
/// loader + installer combination.
pub(in crate::app) fn fabric_server_jar(
    minecraft_version: &str,
    loader_version: &str,
    installer_version: &str,
) -> (String, String) {
    (
        format!("fabric-server-mc.{minecraft_version}-loader.{loader_version}.jar"),
        format!(
            "{FABRIC_META}/versions/loader/{minecraft_version}/{loader_version}/{installer_version}/server/jar"
        ),
    )
}

fn resolve_fabric(
    client: &reqwest::blocking::Client,
    version: &str,
) -> Result<ResolvedProvider, String> {
    let loaders_text = fetch_text(client, &format!("{FABRIC_META}/versions/loader/{version}"))?;
    let loader_entries: Vec<FabricLoaderEntry> =
        serde_json::from_str(&loaders_text).map_err(|err| err.to_string())?;
    let loaders: Vec<FabricVersionInfo> = loader_entries
        .into_iter()
        .map(|entry| entry.loader)
        .collect();
    let loader = pick_stable_fabric_version(&loaders)
        .ok_or_else(|| format!("No Fabric loader is available for Minecraft {version}."))?
        .clone();

    let installer = latest_fabric_installer(client)?;

    let game_stable = fabric_game_versions(client)
        .ok()
        .and_then(|versions| {
            versions
                .iter()
                .find(|entry| entry.version == version)
                .map(|entry| entry.stable)
        })
        .unwrap_or_else(|| !version_is_unstable(version));

    // The vanilla metadata carries the authoritative Java requirement for this
    // Minecraft version; Fabric itself follows it. Best-effort only.
    let jdk_versions = resolve_vanilla(client, version)
        .map(|resolved| resolved.jdk_versions)
        .unwrap_or_default();

    let (file, download_url) = fabric_server_jar(version, &loader.version, &installer);

    Ok(ResolvedProvider {
        name: "fabric".to_string(),
        file,
        download_url,
        provider_version: loader.version,
        minecraft_version: version.to_string(),
        jdk_versions,
        stable: game_stable && loader.stable,
        size_bytes: None,
        sha256: None,
        sha1: None,
        md5: None,
    })
}

// ---------------------------------------------------------------------------
// Purpur (api.purpurmc.org) — a Paper fork, so plugin-kind + /tps telemetry
// ---------------------------------------------------------------------------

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

fn purpur_list_entries(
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

fn resolve_purpur(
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

// ---------------------------------------------------------------------------
// BungeeCord (ci.md-5.net Jenkins) — a rolling proxy with a single latest jar
// ---------------------------------------------------------------------------

const BUNGEE_LATEST_BUILD: &str =
    "https://ci.md-5.net/job/BungeeCord/lastSuccessfulBuild/buildNumber";
const BUNGEE_ARTIFACT: &str = "https://ci.md-5.net/job/BungeeCord/lastSuccessfulBuild/artifact/bootstrap/target/BungeeCord.jar";

/// BungeeCord publishes only a single rolling "latest" build (no per-version
/// history), so the picker gets one entry. This never touches the network — the
/// build number is resolved lazily on download.
fn bungee_list_entries() -> Vec<ProviderVersionEntry> {
    vec![ProviderVersionEntry {
        provider: "bungeecord".to_string(),
        tab: "proxies".to_string(),
        version: "latest".to_string(),
        minecraft_version: "proxy".to_string(),
        stability: "stable".to_string(),
    }]
}

fn resolve_bungeecord(client: &reqwest::blocking::Client) -> Result<ResolvedProvider, String> {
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

// ---------------------------------------------------------------------------
// Forge (files.minecraftforge.net promotions + maven.minecraftforge.net)
// ---------------------------------------------------------------------------
//
// Forge ships an installer, not a server jar: the picker lists Minecraft
// versions, and `install_loader_server` downloads and runs the installer into
// the new server's directory (see `loader_install.rs`).

const FORGE_PROMOTIONS: &str =
    "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";
const FORGE_MAVEN: &str = "https://maven.minecraftforge.net/net/minecraftforge/forge";
/// The oldest Minecraft version whose Forge builds publish an installer.
const FORGE_MIN_INSTALLER_VERSION: [u32; 3] = [1, 5, 2];

#[derive(Deserialize)]
struct ForgePromotionsResponse {
    /// `"<minecraft>-latest"` / `"<minecraft>-recommended"` → Forge version,
    /// oldest Minecraft version first.
    promos: OrderedMap<String>,
}

/// The promoted Forge builds for one Minecraft version.
#[derive(Debug, PartialEq)]
struct ForgePromo {
    minecraft_version: String,
    /// Forge's own "stable" marker.
    recommended: Option<String>,
    latest: Option<String>,
}

impl ForgePromo {
    fn is_stable(&self) -> bool {
        self.recommended.is_some()
            && !version_is_unstable(&self.minecraft_version)
            && !self.minecraft_version.contains("_pre")
    }

    /// The build a new server gets: recommended when there is one, else latest.
    fn build(&self) -> Option<&str> {
        self.recommended.as_deref().or(self.latest.as_deref())
    }
}

/// Leading numeric parts of a version (`"1.7.10_pre4"` → `[1, 7, 10]`).
fn numeric_version_prefix(version: &str) -> Vec<u32> {
    let mut parts = Vec::new();
    for segment in version.split('.') {
        let digits: String = segment.chars().take_while(char::is_ascii_digit).collect();
        let Ok(value) = digits.parse() else { break };
        parts.push(value);
        if digits.len() != segment.len() {
            break;
        }
    }
    parts
}

/// Groups the promotions by Minecraft version, newest first, dropping versions
/// older than Forge's installer.
fn parse_forge_promotions(text: &str) -> Result<Vec<ForgePromo>, String> {
    let response: ForgePromotionsResponse =
        serde_json::from_str(text).map_err(|err| err.to_string())?;

    let mut promos: Vec<ForgePromo> = Vec::new();
    for (key, forge_version) in response.promos.0 {
        let Some((minecraft_version, kind)) = key.rsplit_once('-') else {
            continue;
        };
        if numeric_version_prefix(minecraft_version).as_slice()
            < FORGE_MIN_INSTALLER_VERSION.as_slice()
        {
            continue;
        }
        let index = match promos
            .iter()
            .position(|promo| promo.minecraft_version == minecraft_version)
        {
            Some(index) => index,
            None => {
                promos.push(ForgePromo {
                    minecraft_version: minecraft_version.to_string(),
                    recommended: None,
                    latest: None,
                });
                promos.len() - 1
            }
        };
        match kind {
            "recommended" => promos[index].recommended = Some(forge_version),
            "latest" => promos[index].latest = Some(forge_version),
            _ => {}
        }
    }

    promos.retain(|promo| promo.build().is_some());
    promos.reverse();
    Ok(promos)
}

fn forge_promotions(client: &reqwest::blocking::Client) -> Result<Vec<ForgePromo>, String> {
    let text = fetch_cached(
        client,
        FORGE_PROMOTIONS,
        "forge-promotions.json",
        LIST_CACHE_TTL_SECS,
    )?;
    parse_forge_promotions(&text)
}

fn forge_list_entries(
    client: &reqwest::blocking::Client,
    include_unstable: bool,
) -> Result<Vec<ProviderVersionEntry>, String> {
    Ok(forge_promotions(client)?
        .into_iter()
        .filter(|promo| promo.is_stable() || include_unstable)
        .map(|promo| ProviderVersionEntry {
            provider: "forge".to_string(),
            tab: "modded".to_string(),
            stability: if promo.is_stable() {
                "stable"
            } else {
                "unstable"
            }
            .to_string(),
            version: promo.minecraft_version.clone(),
            minecraft_version: promo.minecraft_version,
        })
        .collect())
}

/// Picks the Maven coordinate for a Forge build. Most are
/// `<minecraft>-<forge>`, but some legacy builds carry a branch suffix
/// (`1.7.10-10.13.4.1614-1.7.10`), so the published version list decides.
fn pick_forge_coordinate(
    maven_metadata: &str,
    minecraft_version: &str,
    forge_version: &str,
) -> String {
    let base = format!("{minecraft_version}-{forge_version}");
    let suffixed = format!("{base}-");
    let mut fallback = None;
    for chunk in maven_metadata.split("<version>").skip(1) {
        let Some((version, _)) = chunk.split_once("</version>") else {
            continue;
        };
        let version = version.trim();
        if version == base {
            return base;
        }
        if fallback.is_none() && version.starts_with(&suffixed) {
            fallback = Some(version.to_string());
        }
    }
    fallback.unwrap_or(base)
}

/// Where to download a Forge installer, and the SHA-1 Forge publishes for it.
pub(in crate::app) struct ForgeInstaller {
    pub(in crate::app) url: String,
    pub(in crate::app) sha1: Option<String>,
}

pub(in crate::app) fn forge_installer(
    client: &reqwest::blocking::Client,
    minecraft_version: &str,
    forge_version: &str,
) -> Result<ForgeInstaller, String> {
    if !super::modpack::is_safe_version(minecraft_version)
        || !super::modpack::is_safe_version(forge_version)
    {
        return Err(format!(
            "Invalid Forge version: {minecraft_version:?} / {forge_version:?}."
        ));
    }

    // Best-effort: without the metadata, the plain coordinate covers every
    // modern build.
    let coordinate = fetch_cached(
        client,
        &format!("{FORGE_MAVEN}/maven-metadata.xml"),
        "forge-maven-metadata.xml",
        LIST_CACHE_TTL_SECS,
    )
    .map(|metadata| pick_forge_coordinate(&metadata, minecraft_version, forge_version))
    .unwrap_or_else(|_| format!("{minecraft_version}-{forge_version}"));

    let url = format!("{FORGE_MAVEN}/{coordinate}/forge-{coordinate}-installer.jar");
    let sha1 = published_maven_sha1(client, &url);

    Ok(ForgeInstaller { url, sha1 })
}

/// The SHA-1 a Maven repository publishes next to an artifact (`<url>.sha1`).
/// Best-effort: `None` when it is missing or not a SHA-1.
fn published_maven_sha1(client: &reqwest::blocking::Client, url: &str) -> Option<String> {
    fetch_text(client, &format!("{url}.sha1"))
        .ok()
        .and_then(|text| normalized_hex(&text, 40))
}

/// `text` trimmed and lowercased when it is exactly `len` hex digits.
fn normalized_hex(text: &str, len: usize) -> Option<String> {
    let hex = text.trim().to_lowercase();
    (hex.len() == len && hex.chars().all(|ch| ch.is_ascii_hexdigit())).then_some(hex)
}

/// Where to download a NeoForge installer from `maven` (its Maven repository
/// root for `net/neoforged/neoforge`), and the SHA-1 published next to it.
pub(in crate::app) fn neoforge_installer(
    client: &reqwest::blocking::Client,
    maven: &str,
    loader_version: &str,
) -> ForgeInstaller {
    let url = format!("{maven}/{loader_version}/neoforge-{loader_version}-installer.jar");
    let sha1 = published_maven_sha1(client, &url);
    ForgeInstaller { url, sha1 }
}

/// The Forge build a new server of this Minecraft version gets.
pub(in crate::app) fn resolve_forge_build(
    client: &reqwest::blocking::Client,
    minecraft_version: &str,
) -> Result<(String, bool), String> {
    let promos = forge_promotions(client)?;
    let promo = promos
        .iter()
        .find(|promo| promo.minecraft_version == minecraft_version)
        .ok_or_else(|| format!("Forge has no build for Minecraft {minecraft_version}."))?;
    let build = promo
        .build()
        .ok_or_else(|| format!("Forge has no build for Minecraft {minecraft_version}."))?;
    Ok((build.to_string(), promo.is_stable()))
}

fn resolve_forge(
    client: &reqwest::blocking::Client,
    version: &str,
) -> Result<ResolvedProvider, String> {
    let (forge_version, stable) = resolve_forge_build(client, version)?;
    let installer = forge_installer(client, version, &forge_version)?;

    // Forge follows the Minecraft version's Java requirement. Best-effort only.
    let jdk_versions = resolve_vanilla(client, version)
        .map(|resolved| resolved.jdk_versions)
        .unwrap_or_default();

    Ok(ResolvedProvider {
        name: "forge".to_string(),
        // Not a server jar: `install_loader_server` runs it and reports the
        // real launch file.
        file: format!("forge-{version}-{forge_version}-installer.jar"),
        download_url: installer.url,
        provider_version: forge_version,
        minecraft_version: version.to_string(),
        jdk_versions,
        stable,
        size_bytes: None,
        sha256: None,
        sha1: installer.sha1,
        md5: None,
    })
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub(in crate::app) async fn list_provider_versions(
    payload: ListProviderVersionsPayload,
) -> Result<Vec<ProviderVersionEntry>, String> {
    run_blocking(move || list_provider_versions_blocking(&payload)).await
}

fn list_provider_versions_blocking(
    payload: &ListProviderVersionsPayload,
) -> Result<Vec<ProviderVersionEntry>, String> {
    let client = http_client(API_TIMEOUT)?;
    let include_unstable = payload.include_unstable;

    match payload.tab.trim().to_lowercase().as_str() {
        "plugin" => {
            let mut entries = fill_list_entries(&client, "paper", "plugin", include_unstable)?;
            entries.extend(fill_list_entries(
                &client,
                "folia",
                "plugin",
                include_unstable,
            )?);
            entries.extend(purpur_list_entries(&client, include_unstable)?);
            Ok(entries)
        }
        "proxies" => {
            let mut entries = fill_list_entries(&client, "velocity", "proxies", include_unstable)?;
            entries.extend(bungee_list_entries());
            Ok(entries)
        }
        "vanilla" => vanilla_list_entries(&client, include_unstable),
        "modded" => {
            let mut entries = fabric_list_entries(&client, include_unstable)?;
            entries.extend(forge_list_entries(&client, include_unstable)?);
            Ok(entries)
        }
        other => Err(format!("Unsupported provider tab: {other}.")),
    }
}

#[tauri::command]
pub(in crate::app) async fn resolve_provider_version(
    payload: ResolveProviderVersionPayload,
) -> Result<ResolvedProvider, String> {
    run_blocking(move || resolve_provider_version_blocking(&payload)).await
}

fn resolve_provider_version_blocking(
    payload: &ResolveProviderVersionPayload,
) -> Result<ResolvedProvider, String> {
    let client = http_client(API_TIMEOUT)?;
    let provider = payload.provider.trim().to_lowercase();
    let version = payload.version.trim();
    if version.is_empty() {
        return Err("A version is required to resolve a provider build.".to_string());
    }

    match provider.as_str() {
        "paper" | "folia" | "velocity" => {
            resolve_fill(&client, &provider, version, payload.stability.as_deref())
        }
        "purpur" => resolve_purpur(&client, version),
        "bungeecord" => resolve_bungeecord(&client),
        "vanilla" => resolve_vanilla(&client, version),
        "fabric" => resolve_fabric(&client, version),
        "forge" => resolve_forge(&client, version),
        other => Err(format!("Unsupported provider: {other}.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_prerelease_markers_as_unstable() {
        for v in [
            "1.21-pre1",
            "1.20.5-rc1",
            "23w13a-snapshot",
            "1.0-experimental",
            "2.0-beta",
            "1.0-alpha",
        ] {
            assert!(version_is_unstable(v), "{v} should be unstable");
        }
    }

    #[test]
    fn release_versions_are_stable() {
        for v in ["1.21", "1.20.1", "1.19.4", "1.8.8"] {
            assert!(!version_is_unstable(v), "{v} should be stable");
        }
    }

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

    /// Serves `routes` (path -> body) over plain HTTP on a loopback port, 404 for
    /// anything else, and returns the base URL. The thread lives until the test
    /// process exits.
    fn serve_http(routes: Vec<(&'static str, &'static str)>) -> String {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(&stream);
                let mut request_line = String::new();
                let _ = reader.read_line(&mut request_line);
                let mut header = String::new();
                while reader.read_line(&mut header).is_ok_and(|read| read > 2) {
                    header.clear();
                }
                let path = request_line.split_whitespace().nth(1).unwrap_or("");
                let response = match routes.iter().find(|(route, _)| *route == path) {
                    Some((_, body)) => format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    ),
                    None => {
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_string()
                    }
                };
                let _ = (&stream).write_all(response.as_bytes());
            }
        });
        base
    }

    fn loopback_client() -> reqwest::blocking::Client {
        reqwest::blocking::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap()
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

    #[test]
    fn neoforge_installer_carries_the_published_sha1() {
        let base = serve_http(vec![(
            "/21.1.77/neoforge-21.1.77-installer.jar.sha1",
            "A9993E364706816ABA3E25717850C26C9CD0D89D\n",
        )]);
        let installer = neoforge_installer(&loopback_client(), &base, "21.1.77");
        assert_eq!(
            installer.url,
            format!("{base}/21.1.77/neoforge-21.1.77-installer.jar")
        );
        assert_eq!(
            installer.sha1.as_deref(),
            Some("a9993e364706816aba3e25717850c26c9cd0d89d")
        );
    }

    #[test]
    fn neoforge_installer_without_a_published_sha1_has_none() {
        let base = serve_http(vec![]);
        let installer = neoforge_installer(&loopback_client(), &base, "21.1.77");
        assert_eq!(installer.sha1, None);
    }

    #[test]
    fn bungee_list_has_single_rolling_entry() {
        let entries = bungee_list_entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].provider, "bungeecord");
        assert_eq!(entries[0].tab, "proxies");
        assert_eq!(entries[0].version, "latest");
        assert_eq!(entries[0].minecraft_version, "proxy");
    }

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

    #[test]
    fn forge_promotions_group_newest_first() {
        let json = r#"{"homepage":"x","promos":{
            "1.4.7-latest":"6.6.2.534",
            "1.5.2-latest":"7.8.1.738",
            "1.5.2-recommended":"7.8.1.738",
            "1.7.10_pre4-latest":"10.12.2.1149",
            "1.21.1-latest":"52.1.21",
            "1.21.1-recommended":"52.1.20",
            "1.21.9-latest":"59.0.5",
            "26.3-latest":"66.1.9",
            "26.3-recommended":"66.1.9"
        }}"#;
        let promos = parse_forge_promotions(json).unwrap();
        let versions: Vec<&str> = promos
            .iter()
            .map(|promo| promo.minecraft_version.as_str())
            .collect();
        // 1.4.7 predates the installer, so it is dropped.
        assert_eq!(
            versions,
            ["26.3", "1.21.9", "1.21.1", "1.7.10_pre4", "1.5.2"]
        );

        assert!(promos[0].is_stable());
        assert_eq!(promos[0].build(), Some("66.1.9"));
        // Only a "latest" promotion: offered, but as unstable.
        assert!(!promos[1].is_stable());
        assert_eq!(promos[1].build(), Some("59.0.5"));
        // Recommended wins over a newer latest.
        assert_eq!(promos[2].build(), Some("52.1.20"));
        // A pre-release is never stable.
        assert!(!promos[3].is_stable());
    }

    #[test]
    fn numeric_version_prefix_stops_at_non_digits() {
        assert_eq!(numeric_version_prefix("1.21.1"), [1, 21, 1]);
        assert_eq!(numeric_version_prefix("26.3"), [26, 3]);
        assert_eq!(numeric_version_prefix("1.7.10_pre4"), [1, 7, 10]);
        assert!(numeric_version_prefix("snapshot").is_empty());
    }

    #[test]
    fn forge_coordinate_prefers_exact_then_branch_suffix() {
        let metadata = "<metadata><versioning><versions>\
            <version>1.7.10-10.13.4.1614-1.7.10</version>\
            <version>1.21.1-52.1.20</version>\
            <version>1.21.1-52.1.2</version>\
            </versions></versioning></metadata>";
        assert_eq!(
            pick_forge_coordinate(metadata, "1.21.1", "52.1.2"),
            "1.21.1-52.1.2"
        );
        assert_eq!(
            pick_forge_coordinate(metadata, "1.7.10", "10.13.4.1614"),
            "1.7.10-10.13.4.1614-1.7.10"
        );
        // Unknown builds fall back to the plain coordinate.
        assert_eq!(
            pick_forge_coordinate(metadata, "26.3", "66.1.9"),
            "26.3-66.1.9"
        );
    }
}
