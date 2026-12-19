//! Jar downloads, provider versions and Java runtimes crossing the IPC boundary.

use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DownloadServerJarPayload {
    pub(super) url: String,
    pub(super) preferred_file_name: Option<String>,
    pub(super) download_id: Option<String>,
    /// Expected hashes from `resolve_provider_version`; verified when present.
    #[serde(default)]
    pub(super) sha256: Option<String>,
    #[serde(default)]
    pub(super) sha1: Option<String>,
    #[serde(default)]
    pub(super) md5: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct DownloadServerJarResult {
    pub(super) path: String,
    pub(super) file_name: String,
    pub(super) size_bytes: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ListProviderVersionsPayload {
    pub(super) tab: String,
    #[serde(default)]
    pub(super) include_unstable: bool,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(super) struct ProviderVersionEntry {
    pub(super) provider: String,
    pub(super) tab: String,
    pub(super) version: String,
    pub(super) minecraft_version: String,
    /// "stable" | "unstable" | "release" | "snapshot"
    pub(super) stability: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ResolveProviderVersionPayload {
    pub(super) provider: String,
    pub(super) version: String,
    #[serde(default)]
    pub(super) stability: Option<String>,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(super) struct ResolvedProvider {
    pub(super) name: String,
    pub(super) file: String,
    pub(super) download_url: String,
    pub(super) provider_version: String,
    pub(super) minecraft_version: String,
    pub(super) jdk_versions: Vec<u32>,
    pub(super) stable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) size_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) sha256: Option<String>,
    /// Mojang publishes only a SHA-1 for vanilla server jars.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) sha1: Option<String>,
    /// Purpur publishes only an MD5 per build (an integrity check, not a
    /// security guarantee).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) md5: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct JavaRuntimeInfo {
    pub(super) executable_path: String,
    pub(super) major_version: u32,
    pub(super) version: String,
    pub(super) source: String,
    /// CPU architecture from the runtime's `release` file (`OS_ARCH`), normalized
    /// to `x64`, `x86`, `aarch64`, `arm` or the raw value. `None` = unknown.
    pub(super) arch: Option<String>,
    /// Who built the runtime, from `IMPLEMENTOR` in the `release` file (raw, for
    /// example `Eclipse Adoptium`). `None` = unknown.
    pub(super) vendor: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct JavaRuntimeDetectionResult {
    pub(super) runtimes: Vec<JavaRuntimeInfo>,
    pub(super) errors: Vec<String>,
    pub(super) scanned_candidates: usize,
}
