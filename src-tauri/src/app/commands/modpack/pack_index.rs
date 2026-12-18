//! The .mrpack index, and the checks on the paths and hosts it names.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Component, PathBuf};

/// Hosts the Modrinth modpack spec allows pack files to be downloaded from.
pub(super) const ALLOWED_MRPACK_HOSTS: [&str; 4] = [
    "cdn.modrinth.com",
    "github.com",
    "raw.githubusercontent.com",
    "gitlab.com",
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MrpackIndex {
    pub(super) format_version: u32,
    #[allow(dead_code)]
    pub(super) game: String,
    pub(super) version_id: String,
    pub(super) name: String,
    #[serde(default)]
    pub(super) files: Vec<MrpackFile>,
    pub(super) dependencies: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MrpackFile {
    pub(super) path: String,
    #[serde(default)]
    pub(super) hashes: MrpackHashes,
    #[serde(default)]
    pub(super) env: Option<MrpackEnv>,
    pub(super) downloads: Vec<String>,
    #[serde(default)]
    #[allow(dead_code)]
    pub(super) file_size: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct MrpackHashes {
    #[serde(default)]
    pub(super) sha512: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct MrpackEnv {
    #[serde(default)]
    pub(super) server: Option<String>,
}

pub(super) fn mrpack_file_is_for_server(file: &MrpackFile) -> bool {
    file.env
        .as_ref()
        .and_then(|env| env.server.as_deref())
        .map(|value| !value.eq_ignore_ascii_case("unsupported"))
        .unwrap_or(true)
}

/// Validates a pack-relative path: purely relative, no parent/root components.
pub(super) fn safe_relative_path(raw: &str) -> Option<PathBuf> {
    let normalized = raw.replace('\\', "/");
    let path = PathBuf::from(&normalized);
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => {
                // Reject Windows drive-letter segments (e.g. "C:") even when
                // running on a platform whose `Path` parser doesn't treat
                // them as a `Prefix` component (Linux), since archives are
                // portable across the Windows/Linux hosts mserve supports.
                if part.to_str().is_none_or(|s| s.contains(':')) {
                    return None;
                }
                clean.push(part);
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    if clean.as_os_str().is_empty() {
        None
    } else {
        Some(clean)
    }
}

pub(super) fn is_allowed_mrpack_host(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|parsed| {
        parsed.scheme() == "https"
            && parsed.host_str().is_some_and(|host| {
                ALLOWED_MRPACK_HOSTS
                    .iter()
                    .any(|allowed| host.eq_ignore_ascii_case(allowed))
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mrpack_index() {
        let json = r#"{
            "formatVersion": 1,
            "game": "minecraft",
            "versionId": "1.0.0",
            "name": "Example Pack",
            "files": [
                {
                    "path": "mods/example.jar",
                    "hashes": {"sha1": "a", "sha512": "b"},
                    "env": {"client": "required", "server": "required"},
                    "downloads": ["https://cdn.modrinth.com/data/x/versions/y/example.jar"],
                    "fileSize": 123
                },
                {
                    "path": "mods/client-only.jar",
                    "hashes": {"sha512": "c"},
                    "env": {"client": "required", "server": "unsupported"},
                    "downloads": ["https://cdn.modrinth.com/z.jar"]
                }
            ],
            "dependencies": {"minecraft": "1.21.1", "neoforge": "21.1.77"}
        }"#;
        let index: MrpackIndex = serde_json::from_str(json).unwrap();
        assert_eq!(index.format_version, 1);
        assert_eq!(index.name, "Example Pack");
        assert_eq!(index.files.len(), 2);
        assert!(mrpack_file_is_for_server(&index.files[0]));
        assert!(!mrpack_file_is_for_server(&index.files[1]));
        assert_eq!(index.dependencies["neoforge"], "21.1.77");
    }

    #[test]
    fn files_without_env_default_to_server_supported() {
        let json = r#"{
            "path": "mods/x.jar",
            "hashes": {},
            "downloads": ["https://cdn.modrinth.com/x.jar"]
        }"#;
        let file: MrpackFile = serde_json::from_str(json).unwrap();
        assert!(mrpack_file_is_for_server(&file));
    }

    #[test]
    fn rejects_unsafe_pack_paths() {
        assert!(safe_relative_path("mods/example.jar").is_some());
        assert!(safe_relative_path("config/nested/ok.toml").is_some());
        assert!(safe_relative_path("../escape.jar").is_none());
        assert!(safe_relative_path("mods/../../escape.jar").is_none());
        assert!(safe_relative_path("/absolute.jar").is_none());
        assert!(safe_relative_path("C:\\windows\\evil.jar").is_none());
        assert!(safe_relative_path("").is_none());
    }

    #[test]
    fn enforces_mrpack_host_allowlist() {
        assert!(is_allowed_mrpack_host(
            "https://cdn.modrinth.com/data/a/b.mrpack"
        ));
        assert!(is_allowed_mrpack_host(
            "https://github.com/x/y/releases/z.jar"
        ));
        assert!(!is_allowed_mrpack_host(
            "https://evil.example.com/pack.mrpack"
        ));
        assert!(!is_allowed_mrpack_host(
            "http://cdn.modrinth.com/insecure.jar"
        ));
    }
}
