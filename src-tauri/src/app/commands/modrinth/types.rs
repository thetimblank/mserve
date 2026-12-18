//! Modrinth API responses, and the payloads the frontend sends and receives.

use serde::{Deserialize, Serialize};

// Modrinth's JSON is snake_case; the IPC boundary is
// camelCase, so these structs deserialize snake_case and serialize camelCase.

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct ModrinthSearchPayload {
    #[serde(default)]
    pub(super) query: String,
    pub(super) project_type: String,
    #[serde(default)]
    pub(super) loaders: Vec<String>,
    #[serde(default)]
    pub(super) game_versions: Vec<String>,
    #[serde(default)]
    pub(super) categories: Vec<String>,
    #[serde(default)]
    pub(super) index: Option<String>,
    #[serde(default)]
    pub(super) offset: u32,
    #[serde(default)]
    pub(super) limit: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all(serialize = "camelCase", deserialize = "snake_case"))]
pub(in crate::app) struct ModrinthSearchHit {
    pub(super) project_id: String,
    pub(super) slug: String,
    pub(super) title: String,
    pub(super) description: String,
    #[serde(default)]
    pub(super) categories: Vec<String>,
    #[serde(default)]
    pub(super) display_categories: Vec<String>,
    #[serde(default)]
    pub(super) versions: Vec<String>,
    #[serde(default)]
    pub(super) downloads: u64,
    #[serde(default)]
    pub(super) follows: u64,
    #[serde(default)]
    pub(super) icon_url: Option<String>,
    #[serde(default)]
    pub(super) author: String,
    #[serde(default)]
    pub(super) date_modified: String,
    #[serde(default)]
    pub(super) server_side: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all(serialize = "camelCase", deserialize = "snake_case"))]
pub(in crate::app) struct ModrinthSearchResult {
    pub(super) hits: Vec<ModrinthSearchHit>,
    pub(super) offset: u32,
    pub(super) limit: u32,
    pub(super) total_hits: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct ModrinthProjectPayload {
    pub(super) id_or_slug: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all(serialize = "camelCase", deserialize = "snake_case"))]
pub(in crate::app) struct ModrinthProject {
    pub(super) id: String,
    pub(super) slug: String,
    pub(super) title: String,
    pub(super) description: String,
    #[serde(default)]
    pub(super) body: String,
    #[serde(default)]
    pub(super) categories: Vec<String>,
    #[serde(default)]
    pub(super) additional_categories: Vec<String>,
    #[serde(default)]
    pub(super) game_versions: Vec<String>,
    #[serde(default)]
    pub(super) loaders: Vec<String>,
    #[serde(default)]
    pub(super) downloads: u64,
    #[serde(default)]
    pub(super) followers: u64,
    #[serde(default)]
    pub(super) icon_url: Option<String>,
    #[serde(default)]
    pub(super) source_url: Option<String>,
    #[serde(default)]
    pub(super) updated: String,
    #[serde(default)]
    pub(super) published: String,
    pub(super) project_type: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct ModrinthVersionsPayload {
    pub(super) id_or_slug: String,
    #[serde(default)]
    pub(super) loaders: Vec<String>,
    #[serde(default)]
    pub(super) game_versions: Vec<String>,
}

/// Raw Modrinth version shape (subset).
#[derive(Debug, Deserialize)]
pub(super) struct ModrinthVersionRaw {
    pub(super) id: String,
    pub(super) project_id: String,
    pub(super) name: String,
    pub(super) version_number: String,
    #[serde(default)]
    pub(super) game_versions: Vec<String>,
    #[serde(default)]
    pub(super) loaders: Vec<String>,
    pub(super) version_type: String,
    #[serde(default)]
    pub(super) date_published: String,
    #[serde(default)]
    pub(super) downloads: u64,
    #[serde(default)]
    pub(super) files: Vec<ModrinthVersionFileRaw>,
}

#[derive(Debug, Deserialize)]
pub(super) struct ModrinthVersionFileRaw {
    pub(super) url: String,
    pub(super) filename: String,
    #[serde(default)]
    pub(super) primary: bool,
    #[serde(default)]
    pub(super) size: u64,
    #[serde(default)]
    pub(super) hashes: ModrinthFileHashes,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct ModrinthFileHashes {
    #[serde(default)]
    pub(super) sha512: Option<String>,
}

/// One installable version row, flattened to its primary file.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct ModrinthVersionEntry {
    pub(super) version_id: String,
    pub(super) project_id: String,
    pub(super) name: String,
    pub(super) version_number: String,
    pub(super) game_versions: Vec<String>,
    pub(super) loaders: Vec<String>,
    /// "release" | "beta" | "alpha"
    pub(super) version_type: String,
    pub(super) date_published: String,
    pub(super) downloads: u64,
    pub(super) file_url: String,
    pub(super) file_name: String,
    pub(super) file_size_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) sha512: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all(serialize = "camelCase", deserialize = "snake_case"))]
pub(in crate::app) struct ModrinthCategoryTag {
    pub(super) name: String,
    pub(super) project_type: String,
    pub(super) header: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all(serialize = "camelCase", deserialize = "snake_case"))]
pub(in crate::app) struct ModrinthGameVersionTag {
    pub(super) version: String,
    pub(super) version_type: String,
    #[serde(default)]
    pub(super) major: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct ModrinthTags {
    pub(super) categories: Vec<ModrinthCategoryTag>,
    pub(super) game_versions: Vec<ModrinthGameVersionTag>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct InstallModrinthFilePayload {
    pub(super) directory: String,
    /// "plugin" | "datapack" | "mod"
    pub(super) item_type: String,
    pub(super) url: String,
    pub(super) file_name: String,
    #[serde(default)]
    pub(super) sha512: Option<String>,
    pub(super) project_id: String,
    pub(super) version_id: String,
    pub(super) name: String,
    pub(super) page_url: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct InstallModrinthFileResult {
    pub(super) file: String,
    pub(super) size_bytes: u64,
}
