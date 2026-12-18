mod bungeecord;
mod fabric;
mod fill;
mod forge;
mod http_cache;
mod purpur;
#[cfg(test)]
mod test_http;
mod vanilla;

use super::super::support::http_client;
use super::super::{
    ListProviderVersionsPayload, ProviderVersionEntry, ResolveProviderVersionPayload,
    ResolvedProvider,
};
use super::run_blocking;
use serde::Deserialize;
use serde::de::{MapAccess, Visitor};

use bungeecord::{bungee_list_entries, resolve_bungeecord};
pub(in crate::app) use fabric::*;
use fill::{fill_list_entries, resolve_fill};
pub(in crate::app) use forge::*;
pub(in crate::app) use http_cache::*;
use purpur::{purpur_list_entries, resolve_purpur};
pub(in crate::app) use vanilla::*;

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
}
