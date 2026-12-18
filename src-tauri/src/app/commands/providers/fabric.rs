//! Fabric, from the Fabric meta API.

use super::http_cache::{LIST_CACHE_TTL_SECS, fetch_cached, fetch_text};
use super::vanilla::resolve_vanilla;
use super::version_is_unstable;
use crate::app::{ProviderVersionEntry, ResolvedProvider};
use serde::Deserialize;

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

pub(super) fn fabric_list_entries(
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

pub(super) fn resolve_fabric(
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
