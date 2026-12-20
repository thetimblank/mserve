//! Finds and caches the real provider jars the matrix boots.

use serde::Deserialize;
use serde::de::{MapAccess, Visitor};
use std::path::PathBuf;
use std::time::Duration;

pub(super) fn cache_dir() -> PathBuf {
    // Cached under target/ so reruns reuse downloaded jars.
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/e2e-cache");
    std::fs::create_dir_all(&dir).expect("create e2e cache dir");
    dir
}

pub(super) fn http_client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .user_agent("mserve-e2e/1.0")
        .timeout(Duration::from_secs(120))
        .build()
        .expect("build http client")
}

fn get_json(client: &reqwest::blocking::Client, url: &str) -> serde_json::Value {
    let text = client.get(url).send().expect("GET").text().expect("body");
    serde_json::from_str(&text).expect("parse json")
}

/// Downloads `url` into the cache (skipping if already present) and returns the path.
pub(super) fn download_cached(
    client: &reqwest::blocking::Client,
    url: &str,
    file_name: &str,
) -> PathBuf {
    let path = cache_dir().join(file_name);
    if path.exists()
        && std::fs::metadata(&path)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
    {
        return path;
    }
    let bytes = client
        .get(url)
        .send()
        .expect("GET jar")
        .bytes()
        .expect("jar bytes");
    std::fs::write(&path, &bytes).expect("write jar");
    path
}

const FILL_BASE: &str = "https://fill.papermc.io/v3";

/// A version string carrying a pre-release marker — mirrors the app's filter so
/// the matrix boots a genuine stable release, not a snapshot.
pub(super) fn version_is_unstable(version: &str) -> bool {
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

/// Preserves the *document order* of the Fill `versions` object (newest-first).
/// A plain `serde_json::Value` would land the object in a `BTreeMap` and re-sort
/// the keys lexicographically ("1.10" < "1.8"), which is how this matrix used to
/// silently boot an ancient release. This mirrors `providers/fill.rs`.
pub(super) struct OrderedFamilies(pub(super) Vec<(String, Vec<String>)>);

impl<'de> Deserialize<'de> for OrderedFamilies {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct FamilyVisitor;
        impl<'de> Visitor<'de> for FamilyVisitor {
            type Value = OrderedFamilies;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a versions object")
            }
            fn visit_map<M>(self, mut access: M) -> Result<Self::Value, M::Error>
            where
                M: MapAccess<'de>,
            {
                let mut families = Vec::new();
                while let Some((family, versions)) = access.next_entry::<String, Vec<String>>()? {
                    families.push((family, versions));
                }
                Ok(OrderedFamilies(families))
            }
        }
        deserializer.deserialize_map(FamilyVisitor)
    }
}

#[derive(Deserialize)]
pub(super) struct FillProject {
    pub(super) versions: OrderedFamilies,
}

#[derive(Deserialize)]
struct FillBuild {
    id: u64,
    channel: String,
    downloads: std::collections::BTreeMap<String, FillDownload>,
}

#[derive(Deserialize)]
struct FillDownload {
    url: String,
}

/// Resolves the newest stable `server:default` jar for a Fill project (paper/velocity),
/// honouring document order instead of lexicographic key order.
pub(super) fn resolve_fill_jar(
    client: &reqwest::blocking::Client,
    project: &str,
) -> (String, String) {
    let text = client
        .get(format!("{FILL_BASE}/projects/{project}"))
        .send()
        .expect("GET fill project")
        .text()
        .expect("fill project body");
    let project_data: FillProject = serde_json::from_str(&text).expect("parse fill project");

    let all_versions = || project_data.versions.0.iter().flat_map(|(_, v)| v.iter());
    let version = all_versions()
        .find(|v| !version_is_unstable(v))
        .or_else(|| all_versions().next())
        .expect("a version")
        .clone();

    resolve_fill_build(client, project, &version)
}

/// Resolves the newest stable `server:default` jar of one `version` of a Fill
/// project (for a case that needs a known protocol).
pub(super) fn resolve_fill_build(
    client: &reqwest::blocking::Client,
    project: &str,
    version: &str,
) -> (String, String) {
    let builds_text = client
        .get(format!(
            "{FILL_BASE}/projects/{project}/versions/{version}/builds"
        ))
        .send()
        .expect("GET fill builds")
        .text()
        .expect("fill builds body");
    let builds: Vec<FillBuild> = serde_json::from_str(&builds_text).expect("parse fill builds");

    // Builds are newest-first; prefer the newest STABLE build, else the newest overall.
    let chosen = builds
        .iter()
        .find(|b| b.channel.eq_ignore_ascii_case("STABLE"))
        .or_else(|| builds.first())
        .expect("a build");
    let download = chosen
        .downloads
        .get("server:default")
        .or_else(|| chosen.downloads.values().next())
        .expect("a download");

    (
        download.url.clone(),
        format!("{project}-{version}-{}.jar", chosen.id),
    )
}

/// Resolves the newest vanilla *release* whose required Java major the host JVM can
/// actually run (Mojang publishes `javaVersion.majorVersion` per version). Walking
/// newest-first and stopping at the first compatible release means the matrix always
/// boots a real server instead of crashing on a jar built for a newer JDK.
pub(super) fn resolve_vanilla_jar(
    client: &reqwest::blocking::Client,
    host_java_major: u32,
) -> Option<(String, String)> {
    let manifest = get_json(
        client,
        "https://launchermeta.mojang.com/mc/game/version_manifest_v2.json",
    );
    let versions = manifest["versions"].as_array()?;
    for version in versions {
        if version["type"].as_str() != Some("release") {
            continue;
        }
        let id = version["id"].as_str()?;
        let url = version["url"].as_str()?;
        let detail = get_json(client, url);
        let Some(server_url) = detail["downloads"]["server"]["url"].as_str() else {
            continue;
        };
        // 0 = unknown (pre-1.17 versions omit it); treat as always compatible.
        let required = detail["javaVersion"]["majorVersion"].as_u64().unwrap_or(0) as u32;
        if required == 0 || required <= host_java_major {
            return Some((server_url.to_string(), format!("vanilla-{id}.jar")));
        }
    }
    None
}
