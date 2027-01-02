//! The server provider: inferred from the jar name, then normalized.

use super::default_supported_telemetry;
use crate::app::MserveProvider;

fn default_jdk_versions_for_provider(provider_name: &str) -> Vec<u32> {
    match provider_name {
        "velocity" | "bungeecord" | "forge" => vec![17, 21],
        _ => vec![21],
    }
}

pub(in crate::app::support) fn normalize_provider_name(raw: &str) -> Option<String> {
    let normalized = raw.trim().to_lowercase();
    if normalized.is_empty() {
        return None;
    }

    if normalized.contains("purpur") {
        return Some("purpur".to_string());
    }
    if normalized.contains("paper") {
        return Some("paper".to_string());
    }
    if normalized.contains("folia") {
        return Some("folia".to_string());
    }
    if normalized.contains("fabric") {
        return Some("fabric".to_string());
    }
    // "neoforge" contains "forge", so it must be checked first.
    if normalized.contains("neoforge") {
        return Some("neoforge".to_string());
    }
    if normalized.contains("forge") {
        return Some("forge".to_string());
    }
    if normalized.contains("spigot") || normalized.contains("bukkit") {
        return Some("spigot".to_string());
    }
    if normalized.contains("velocity") {
        return Some("velocity".to_string());
    }
    if normalized.contains("bungeecord")
        || normalized.contains("bungee")
        || normalized.contains("waterfall")
    {
        return Some("bungeecord".to_string());
    }
    if normalized.contains("vanilla")
        || normalized.contains("mojang")
        || normalized.contains("minecraft")
    {
        return Some("vanilla".to_string());
    }

    None
}

pub(in crate::app) fn infer_provider_from_jar_file(file_name: &str) -> Option<String> {
    normalize_provider_name(file_name)
}

/// The first dotted numeric version in a jar name: `paper-1.20.1-196.jar` →
/// `1.20.1`, `minecraft_server.1.21.jar` → `1.21`.
pub(in crate::app) fn infer_version_from_jar_file(file_name: &str) -> Option<String> {
    let normalized = file_name.trim().to_lowercase();
    let stem = normalized.strip_suffix(".jar").unwrap_or(&normalized);

    for token in stem
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '.')
        .filter(|token| !token.is_empty())
    {
        // Skip a word prefix glued on with a dot (`server.1.21`), then keep the
        // run of numeric segments (`1.21`).
        let version = token
            .split('.')
            .skip_while(|segment| !segment.starts_with(|ch: char| ch.is_ascii_digit()))
            .take_while(|segment| {
                !segment.is_empty() && segment.chars().all(|ch| ch.is_ascii_digit())
            })
            .collect::<Vec<_>>();
        if version.len() >= 2 {
            return Some(version.join("."));
        }
    }

    None
}

/// The version and build in a Velocity jar name, the way downloads store them:
/// `velocity-3.4.0-SNAPSHOT-500.jar` → `3.4.0-SNAPSHOT-500`. `None` without a build.
fn infer_velocity_build(file_name: &str) -> Option<String> {
    let start = file_name.find(&infer_version_from_jar_file(file_name)?)?;
    let (full_version, _extension) = file_name[start..].rsplit_once('.')?;
    let (_family, build) = full_version.rsplit_once('-')?;
    (!build.is_empty() && build.chars().all(|ch| ch.is_ascii_digit()))
        .then(|| full_version.to_string())
}

/// The build in a Paper, Folia or Purpur download's name: `paper-1.20.1-196.jar`
/// → `196`. `None` for any other shape, so a `rc1` or a hash is never a build.
fn infer_build(file_name: &str, provider_name: &str) -> Option<String> {
    let version = infer_version_from_jar_file(file_name)?;
    let normalized = file_name.trim().to_lowercase();
    let build = normalized
        .strip_suffix(".jar")?
        .strip_prefix(&format!("{provider_name}-{version}-"))?;
    (!build.is_empty() && build.chars().all(|ch| ch.is_ascii_digit())).then(|| build.to_string())
}

/// The Minecraft and loader versions in a Fabric launcher's name, from the meta
/// API (`fabric-server-mc.1.21.1-loader.0.16.9-launcher.1.0.1.jar`) or from
/// mserve (no `-launcher` part). The loader is `None` unless it is dotted digits.
pub(super) fn infer_fabric_launcher(file_name: &str) -> Option<(String, Option<String>)> {
    let normalized = file_name.trim().to_lowercase();
    let (minecraft, rest) = normalized
        .strip_suffix(".jar")?
        .strip_prefix("fabric-server-mc.")?
        .split_once("-loader.")?;
    let loader = rest
        .split_once("-launcher.")
        .map_or(rest, |(loader, _)| loader);
    let is_version = loader
        .split('.')
        .all(|part| !part.is_empty() && part.chars().all(|ch| ch.is_ascii_digit()));
    Some((
        minecraft.to_string(),
        is_version.then(|| loader.to_string()),
    ))
}

pub(in crate::app) fn default_provider_for_file(file_name: &str) -> MserveProvider {
    let provider_name =
        infer_provider_from_jar_file(file_name).unwrap_or_else(|| "vanilla".to_string());
    let inferred_version = infer_version_from_jar_file(file_name).unwrap_or_default();
    let fabric = infer_fabric_launcher(file_name);
    let minecraft_version = if let Some((minecraft, _)) = &fabric {
        minecraft.clone()
    } else if provider_name == "velocity" || provider_name == "bungeecord" {
        if inferred_version.is_empty() {
            "proxy".to_string()
        } else {
            inferred_version.clone()
        }
    } else {
        inferred_version.clone()
    };
    let provider_version = match provider_name.as_str() {
        // Fabric's is the loader version, never the Minecraft version in the name.
        "fabric" => fabric.and_then(|(_, loader)| loader).unwrap_or_default(),
        "velocity" => infer_velocity_build(file_name).unwrap_or(inferred_version),
        "paper" | "folia" | "purpur" => {
            infer_build(file_name, &provider_name).unwrap_or(inferred_version)
        }
        _ => inferred_version,
    };

    MserveProvider {
        name: provider_name.clone(),
        file: file_name.trim().to_string(),
        download_url: None,
        provider_version,
        minecraft_version,
        jdk_versions: default_jdk_versions_for_provider(&provider_name),
        supported_telemetry: default_supported_telemetry(),
        stable: true,
    }
}

pub(in crate::app) fn normalize_provider(
    provider: &MserveProvider,
    fallback_file: &str,
) -> MserveProvider {
    let fallback = default_provider_for_file(fallback_file);
    let name = normalize_provider_name(&provider.name).unwrap_or_else(|| fallback.name.clone());

    let file = provider
        .file
        .trim()
        .strip_prefix("./")
        .unwrap_or(provider.file.trim())
        .to_string();
    let file = if file.is_empty() {
        fallback.file.clone()
    } else {
        file
    };

    let provider_version = provider.provider_version.trim().to_string();
    let minecraft_version = provider.minecraft_version.trim().to_string();

    let mut jdk_versions: Vec<u32> = provider
        .jdk_versions
        .iter()
        .copied()
        .filter(|value| *value > 0)
        .collect();
    jdk_versions.sort_unstable();
    jdk_versions.dedup();
    if jdk_versions.is_empty() {
        jdk_versions = default_jdk_versions_for_provider(&name);
    }

    let supported_telemetry = if provider.supported_telemetry.is_empty() {
        fallback.supported_telemetry.clone()
    } else {
        provider.supported_telemetry.clone()
    };
    let download_url = provider
        .download_url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(std::string::ToString::to_string);

    // Imports used to store the Minecraft version where the build (or Fabric's
    // loader version) goes.
    let named_version = infer_version_from_jar_file(fallback_file).unwrap_or_default();
    let lost_build = matches!(name.as_str(), "paper" | "folia" | "purpur" | "fabric")
        && name == fallback.name
        && provider_version == named_version
        && minecraft_version == named_version;

    MserveProvider {
        name,
        file,
        download_url,
        // Imports used to store only the `3.4.0` of `3.4.0-SNAPSHOT-500`.
        provider_version: if provider_version.is_empty()
            || lost_build
            || fallback
                .provider_version
                .starts_with(&format!("{provider_version}-"))
        {
            fallback.provider_version
        } else {
            provider_version
        },
        minecraft_version: if minecraft_version.is_empty() {
            fallback.minecraft_version
        } else {
            minecraft_version
        },
        jdk_versions,
        supported_telemetry,
        stable: provider.stable,
    }
}

pub(super) fn sanitize_provider(
    raw: Option<&serde_json::Value>,
    fallback_file: &str,
) -> MserveProvider {
    let fallback = default_provider_for_file(fallback_file);
    let Some(value) = raw else {
        return fallback;
    };
    let Some(object) = value.as_object() else {
        return fallback;
    };

    let raw_name = object
        .get("name")
        .and_then(|entry| entry.as_str())
        .unwrap_or(&fallback.name);
    let name = normalize_provider_name(raw_name).unwrap_or_else(|| fallback.name.clone());

    let file = object
        .get("file")
        .and_then(|entry| entry.as_str())
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .unwrap_or(fallback_file)
        .to_string();

    let download_url = object
        .get("download_url")
        .and_then(|entry| entry.as_str())
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(std::string::ToString::to_string);

    let provider_version = object
        .get("provider_version")
        .and_then(|entry| entry.as_str())
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map_or_else(
            || fallback.provider_version.clone(),
            std::string::ToString::to_string,
        );

    let minecraft_version = object
        .get("minecraft_version")
        .and_then(|entry| entry.as_str())
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map_or_else(
            || fallback.minecraft_version.clone(),
            std::string::ToString::to_string,
        );

    let jdk_versions = object
        .get("jdk_versions")
        .and_then(|entry| entry.as_array())
        .map_or_else(
            || fallback.jdk_versions.clone(),
            |items| {
                items
                    .iter()
                    .filter_map(serde_json::Value::as_u64)
                    .filter_map(|item| u32::try_from(item).ok())
                    .collect::<Vec<u32>>()
            },
        );

    let supported_telemetry = object
        .get("supported_telemetry")
        .and_then(|entry| entry.as_array())
        .map_or_else(default_supported_telemetry, |items| {
            items
                .iter()
                .filter_map(|item| item.as_str())
                .map(std::string::ToString::to_string)
                .collect::<Vec<String>>()
        });

    let stable = object
        .get("stable")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(true);

    normalize_provider(
        &MserveProvider {
            name,
            file,
            download_url,
            provider_version,
            minecraft_version,
            jdk_versions,
            supported_telemetry,
            stable,
        },
        fallback_file,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    use serde_json::json;

    #[test]
    fn infers_provider_from_jar_filename() {
        assert_eq!(
            infer_provider_from_jar_file("paper-1.20.1-196.jar").as_deref(),
            Some("paper")
        );
        assert_eq!(
            infer_provider_from_jar_file("folia-1.20.4-15.jar").as_deref(),
            Some("folia")
        );
        assert_eq!(
            infer_provider_from_jar_file("purpur-1.21.8-2497.jar").as_deref(),
            Some("purpur")
        );
        assert_eq!(
            infer_provider_from_jar_file("velocity-3.3.0-SNAPSHOT.jar").as_deref(),
            Some("velocity")
        );
        assert_eq!(
            infer_provider_from_jar_file("spigot-1.19.4.jar").as_deref(),
            Some("spigot")
        );
        assert_eq!(
            infer_provider_from_jar_file("waterfall-1.20.jar").as_deref(),
            Some("bungeecord")
        );
        assert_eq!(
            infer_provider_from_jar_file("minecraft_server.1.21.jar").as_deref(),
            Some("vanilla")
        );
    }

    #[test]
    fn modded_jars_infer_their_loader_provider() {
        assert_eq!(
            infer_provider_from_jar_file("fabric-server-launch.jar").as_deref(),
            Some("fabric")
        );
        // "neoforge" contains "forge" — must resolve to neoforge, not forge.
        assert_eq!(
            infer_provider_from_jar_file("neoforge-21.1.77-installer.jar").as_deref(),
            Some("neoforge")
        );
        assert_eq!(
            infer_provider_from_jar_file("forge-1.20.1-47.2.0.jar").as_deref(),
            Some("forge")
        );
    }

    #[test]
    fn unknown_jar_has_no_inferred_provider() {
        assert_eq!(infer_provider_from_jar_file("custom-server.jar"), None);
        assert_eq!(infer_provider_from_jar_file("server.jar"), None);
        assert_eq!(infer_provider_from_jar_file("   "), None);
    }

    #[test]
    fn infers_version_token_from_jar_filename() {
        assert_eq!(
            infer_version_from_jar_file("fabric 1.20.1 server.jar").as_deref(),
            Some("1.20.1")
        );
        // No dotted numeric token -> None.
        assert_eq!(infer_version_from_jar_file("server.jar"), None);
        assert_eq!(infer_version_from_jar_file("24w14a.jar"), None);
    }

    #[test]
    fn infers_version_from_provider_style_jar_names() {
        assert_eq!(
            infer_version_from_jar_file("paper-1.20.1-196.jar").as_deref(),
            Some("1.20.1")
        );
        assert_eq!(
            infer_version_from_jar_file("minecraft_server.1.21.jar").as_deref(),
            Some("1.21")
        );
        assert_eq!(
            infer_version_from_jar_file("fabric-server-mc.1.21.1-loader.0.16.9-launcher.1.0.1.jar")
                .as_deref(),
            Some("1.21.1")
        );
        // A bare build number is not a version.
        assert_eq!(infer_version_from_jar_file("bungeecord-1922.jar"), None);
    }

    #[test]
    fn default_provider_for_unknown_file_is_vanilla() {
        let provider = default_provider_for_file("custom-server.jar");
        assert_eq!(provider.name, "vanilla");
        assert_eq!(provider.file, "custom-server.jar");
        assert!(provider.stable);
    }

    #[test]
    fn proxy_provider_without_version_gets_proxy_marker() {
        let provider = default_provider_for_file("velocity.jar");
        assert_eq!(provider.name, "velocity");
        assert_eq!(provider.minecraft_version, "proxy");
        // Velocity/BungeeCord get the 17 + 21 JDK set.
        assert_eq!(provider.jdk_versions, vec![17, 21]);
    }

    #[test]
    fn a_velocity_jar_keeps_its_snapshot_and_build() {
        // BUG-053: import kept only `3.4.0`, which the update check can't compare.
        for (file, version) in [
            ("velocity-3.4.0-SNAPSHOT-500.jar", "3.4.0-SNAPSHOT-500"),
            ("velocity-3.4.0-566.jar", "3.4.0-566"),
            // Without a build number there is nothing more to keep.
            ("velocity-3.4.0-SNAPSHOT.jar", "3.4.0"),
            ("velocity-3.4.0.jar", "3.4.0"),
        ] {
            let provider = default_provider_for_file(file);
            assert_eq!(provider.provider_version, version, "{file}");
            assert_eq!(provider.minecraft_version, "3.4.0", "{file}");
        }
        let unversioned = default_provider_for_file("velocity-500.jar");
        assert_eq!(unversioned.provider_version, "");
    }

    #[test]
    fn a_paper_family_jar_keeps_its_build() {
        // BUG-092: import kept only `1.20.1`, which the update check can't compare.
        for (file, build, version) in [
            ("paper-1.20.1-196.jar", "196", "1.20.1"),
            ("folia-1.20.4-15.jar", "15", "1.20.4"),
            ("Purpur-1.21.8-2497.jar", "2497", "1.21.8"),
            ("paper-26.2-7.jar", "7", "26.2"),
            // Any other shape keeps the version it gave before.
            ("paper-1.20.1.jar", "1.20.1", "1.20.1"),
            ("paper-1.21.11-rc3.jar", "1.21.11", "1.21.11"),
            ("paper-1.21.11-rc3-5.jar", "1.21.11", "1.21.11"),
            ("purpur-1.21.1-a1b2c3d.jar", "1.21.1", "1.21.1"),
            ("paper-1.20.1-SNAPSHOT.jar", "1.20.1", "1.20.1"),
            ("my paper 1.20.1-2.jar", "1.20.1", "1.20.1"),
            ("spigot-1.19.4-2.jar", "1.19.4", "1.19.4"),
        ] {
            let provider = default_provider_for_file(file);
            assert_eq!(provider.provider_version, build, "{file}");
            assert_eq!(provider.minecraft_version, version, "{file}");
        }
    }

    #[test]
    fn an_already_imported_paper_server_gets_its_build_back() {
        // BUG-092: servers imported before the fix have `1.20.1` stored.
        let version_for = |stored: &str, minecraft: &str| {
            let raw = json!({
                "name": "paper",
                "provider_version": stored,
                "minecraft_version": minecraft,
            });
            sanitize_provider(Some(&raw), "paper-1.20.1-196.jar").provider_version
        };
        assert_eq!(version_for("1.20.1", "1.20.1"), "196");
        // An update keeps the jar's old name, so a stored build always wins.
        assert_eq!(version_for("210", "1.20.1"), "210");
        assert_eq!(version_for("210", "1.21"), "210");
        assert_eq!(version_for("1.21", "1.21"), "1.21");
    }

    #[test]
    fn an_already_imported_velocity_server_gets_its_build_back() {
        // BUG-053: servers imported before the fix have `3.4.0` stored.
        let version_for = |stored: &str| {
            let raw = json!({ "name": "velocity", "provider_version": stored });
            sanitize_provider(Some(&raw), "velocity-3.4.0-SNAPSHOT-500.jar").provider_version
        };
        assert_eq!(version_for("3.4.0"), "3.4.0-SNAPSHOT-500");
        // An update keeps the jar's old name, so a stored build always wins.
        assert_eq!(version_for("3.4.0-SNAPSHOT-520"), "3.4.0-SNAPSHOT-520");
        assert_eq!(version_for("3.5.0"), "3.5.0");
    }

    #[test]
    fn a_fabric_jar_keeps_its_loader_version() {
        // BUG-132: import kept the Minecraft version where the loader goes.
        for (file, loader, minecraft) in [
            (
                "fabric-server-mc.1.21.1-loader.0.16.9-launcher.1.0.1.jar",
                "0.16.9",
                "1.21.1",
            ),
            ("Fabric-Server-MC.26.2-Loader.0.19.3.jar", "0.19.3", "26.2"),
            (
                "fabric-server-mc.24w14a-loader.0.16.9-launcher.1.0.1.jar",
                "0.16.9",
                "24w14a",
            ),
            (
                "fabric-server-mc.1.21.11-rc3-loader.0.18.1.jar",
                "0.18.1",
                "1.21.11-rc3",
            ),
            // No loader version to read: unknown, never the Minecraft version.
            (
                "fabric-server-mc.1.21.1-loader.0.16.9 (1).jar",
                "",
                "1.21.1",
            ),
            ("fabric-server-1.20.1.jar", "", "1.20.1"),
            ("fabric-server-launch.jar", "", ""),
            ("fabric-server-launcher.jar", "", ""),
        ] {
            let provider = default_provider_for_file(file);
            assert_eq!(provider.name, "fabric", "{file}");
            assert_eq!(provider.provider_version, loader, "{file}");
            assert_eq!(provider.minecraft_version, minecraft, "{file}");
        }
    }

    #[test]
    fn an_already_imported_fabric_server_gets_its_loader_back() {
        // BUG-132: servers imported before the fix have `1.21.1` stored.
        let version_for = |stored: &str, minecraft: &str| {
            let raw = json!({
                "name": "fabric",
                "provider_version": stored,
                "minecraft_version": minecraft,
            });
            sanitize_provider(
                Some(&raw),
                "fabric-server-mc.1.21.1-loader.0.16.9-launcher.1.0.1.jar",
            )
            .provider_version
        };
        assert_eq!(version_for("1.21.1", "1.21.1"), "0.16.9");
        // An update keeps the jar's old name, so a stored loader always wins.
        assert_eq!(version_for("0.16.10", "1.21.1"), "0.16.10");
        assert_eq!(version_for("0.16.10", "1.21.4"), "0.16.10");
        assert_eq!(version_for("1.21.4", "1.21.4"), "1.21.4");
    }

    #[test]
    fn normalize_provider_dedupes_and_sorts_jdks() {
        let raw = MserveProvider {
            name: "PaperMC".to_string(),
            file: "./paper-1.20.1-196.jar".to_string(),
            download_url: None,
            provider_version: " 196 ".to_string(),
            minecraft_version: " 1.20.1 ".to_string(),
            jdk_versions: vec![21, 0, 17, 21, 16],
            supported_telemetry: vec![],
            stable: true,
        };
        let normalized = normalize_provider(&raw, "paper-1.20.1-196.jar");
        assert_eq!(normalized.name, "paper");
        // `./` prefix stripped, fields trimmed.
        assert_eq!(normalized.file, "paper-1.20.1-196.jar");
        assert_eq!(normalized.provider_version, "196");
        assert_eq!(normalized.minecraft_version, "1.20.1");
        // Zero filtered out, sorted, de-duped.
        assert_eq!(normalized.jdk_versions, vec![16, 17, 21]);
    }
}
