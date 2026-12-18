//! Forge and NeoForge installers, from their Maven repositories.

use super::http_cache::{LIST_CACHE_TTL_SECS, fetch_cached, fetch_text};
use super::vanilla::resolve_vanilla;
use super::{OrderedMap, version_is_unstable};
use crate::app::{ProviderVersionEntry, ResolvedProvider};
use serde::Deserialize;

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

pub(super) fn forge_list_entries(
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
    if !super::super::modpack::is_safe_version(minecraft_version)
        || !super::super::modpack::is_safe_version(forge_version)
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
pub(super) fn normalized_hex(text: &str, len: usize) -> Option<String> {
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

pub(super) fn resolve_forge(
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

#[cfg(test)]
mod tests {
    use super::super::test_http::{loopback_client, serve_http};
    use super::*;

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
