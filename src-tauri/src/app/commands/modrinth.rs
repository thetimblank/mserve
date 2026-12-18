mod install;
mod types;

use super::super::support::http_client;
use super::providers::{API_TIMEOUT, fetch_cached, fetch_text};
use super::run_blocking;

pub(in crate::app) use install::*;
pub(in crate::app) use types::*;

const MODRINTH_API: &str = "https://api.modrinth.com/v2";
const TAG_CACHE_TTL_SECS: u64 = 60 * 60; // 1 hour

const ALLOWED_PROJECT_TYPES: [&str; 4] = ["plugin", "datapack", "mod", "modpack"];
const ALLOWED_SEARCH_INDEXES: [&str; 5] =
    ["relevance", "downloads", "follows", "newest", "updated"];

/// Builds the Modrinth `facets` query value. Outer groups AND together, entries
/// inside a group OR — so loaders and game versions each form one OR group,
/// while every explicit category is its own AND group (matches modrinth.com).
fn build_search_facets(
    project_type: &str,
    loaders: &[String],
    game_versions: &[String],
    categories: &[String],
) -> String {
    let mut groups: Vec<Vec<String>> = vec![vec![format!("project_type:{project_type}")]];

    let loader_group: Vec<String> = loaders
        .iter()
        .map(|loader| format!("categories:{loader}"))
        .collect();
    if !loader_group.is_empty() {
        groups.push(loader_group);
    }

    let version_group: Vec<String> = game_versions
        .iter()
        .map(|version| format!("versions:{version}"))
        .collect();
    if !version_group.is_empty() {
        groups.push(version_group);
    }

    for category in categories {
        groups.push(vec![format!("categories:{category}")]);
    }

    serde_json::to_string(&groups).unwrap_or_else(|_| "[]".to_string())
}

/// Plugin/datapack categories live under Modrinth's "mod" tag namespace.
fn tag_project_type(project_type: &str) -> &str {
    match project_type {
        "modpack" => "modpack",
        _ => "mod",
    }
}

fn pick_primary_file(files: &[ModrinthVersionFileRaw]) -> Option<&ModrinthVersionFileRaw> {
    files
        .iter()
        .find(|file| file.primary)
        .or_else(|| files.first())
}

fn to_version_entry(raw: ModrinthVersionRaw) -> Option<ModrinthVersionEntry> {
    let file = pick_primary_file(&raw.files)?;
    Some(ModrinthVersionEntry {
        version_id: raw.id.clone(),
        project_id: raw.project_id.clone(),
        name: raw.name.clone(),
        version_number: raw.version_number.clone(),
        game_versions: raw.game_versions.clone(),
        loaders: raw.loaders.clone(),
        version_type: raw.version_type.clone(),
        date_published: raw.date_published.clone(),
        downloads: raw.downloads,
        file_url: file.url.clone(),
        file_name: file.filename.clone(),
        file_size_bytes: file.size,
        sha512: file.hashes.sha512.clone(),
    })
}

/// Modrinth project ids and slugs are alphanumeric plus `-` / `_`.
fn validate_project_id(raw: &str) -> Result<&str, String> {
    let id = raw.trim();
    if id.is_empty()
        || !id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err("Invalid Modrinth project id.".to_string());
    }
    Ok(id)
}

#[tauri::command]
pub(in crate::app) async fn search_modrinth_projects(
    payload: ModrinthSearchPayload,
) -> Result<ModrinthSearchResult, String> {
    run_blocking(move || search_modrinth_projects_blocking(&payload)).await
}

fn search_modrinth_projects_blocking(
    payload: &ModrinthSearchPayload,
) -> Result<ModrinthSearchResult, String> {
    let project_type = payload.project_type.trim().to_lowercase();
    if !ALLOWED_PROJECT_TYPES.contains(&project_type.as_str()) {
        return Err(format!(
            "Unsupported Modrinth project type: {project_type}."
        ));
    }

    let index = payload
        .index
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("relevance")
        .to_lowercase();
    if !ALLOWED_SEARCH_INDEXES.contains(&index.as_str()) {
        return Err(format!("Unsupported Modrinth sort index: {index}."));
    }

    let facets = build_search_facets(
        &project_type,
        &payload.loaders,
        &payload.game_versions,
        &payload.categories,
    );
    let limit = payload.limit.unwrap_or(20).clamp(1, 100);

    let client = http_client(API_TIMEOUT)?;
    let response = client
        .get(format!("{MODRINTH_API}/search"))
        .query(&[
            ("query", payload.query.trim()),
            ("facets", facets.as_str()),
            ("index", index.as_str()),
            ("offset", payload.offset.to_string().as_str()),
            ("limit", limit.to_string().as_str()),
        ])
        .send()
        .map_err(|err| err.to_string())?;

    if !response.status().is_success() {
        return Err(format!(
            "Modrinth search failed with HTTP status {}.",
            response.status().as_u16()
        ));
    }

    let text = response.text().map_err(|err| err.to_string())?;
    serde_json::from_str(&text).map_err(|err| err.to_string())
}

#[tauri::command]
pub(in crate::app) async fn get_modrinth_project(
    payload: ModrinthProjectPayload,
) -> Result<ModrinthProject, String> {
    run_blocking(move || {
        let id = validate_project_id(&payload.id_or_slug)?;
        let client = http_client(API_TIMEOUT)?;
        let text = fetch_text(&client, &format!("{MODRINTH_API}/project/{id}"))?;
        serde_json::from_str(&text).map_err(|err| err.to_string())
    })
    .await
}

#[tauri::command]
pub(in crate::app) async fn list_modrinth_project_versions(
    payload: ModrinthVersionsPayload,
) -> Result<Vec<ModrinthVersionEntry>, String> {
    run_blocking(move || list_modrinth_project_versions_blocking(&payload)).await
}

fn list_modrinth_project_versions_blocking(
    payload: &ModrinthVersionsPayload,
) -> Result<Vec<ModrinthVersionEntry>, String> {
    let id = validate_project_id(&payload.id_or_slug)?;

    let client = http_client(API_TIMEOUT)?;
    let mut request = client.get(format!("{MODRINTH_API}/project/{id}/version"));
    if !payload.loaders.is_empty() {
        let loaders = serde_json::to_string(&payload.loaders).map_err(|err| err.to_string())?;
        request = request.query(&[("loaders", loaders.as_str())]);
    }
    if !payload.game_versions.is_empty() {
        let versions =
            serde_json::to_string(&payload.game_versions).map_err(|err| err.to_string())?;
        request = request.query(&[("game_versions", versions.as_str())]);
    }

    let response = request.send().map_err(|err| err.to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "Modrinth version listing failed with HTTP status {}.",
            response.status().as_u16()
        ));
    }

    let text = response.text().map_err(|err| err.to_string())?;
    let raw: Vec<ModrinthVersionRaw> =
        serde_json::from_str(&text).map_err(|err| err.to_string())?;
    Ok(raw.into_iter().filter_map(to_version_entry).collect())
}

#[tauri::command]
pub(in crate::app) async fn get_modrinth_tags(
    project_type: String,
) -> Result<ModrinthTags, String> {
    run_blocking(move || get_modrinth_tags_blocking(&project_type)).await
}

fn get_modrinth_tags_blocking(project_type: &str) -> Result<ModrinthTags, String> {
    let normalized = project_type.trim().to_lowercase();
    if !ALLOWED_PROJECT_TYPES.contains(&normalized.as_str()) {
        return Err(format!("Unsupported Modrinth project type: {normalized}."));
    }

    let client = http_client(API_TIMEOUT)?;
    let categories_text = fetch_cached(
        &client,
        &format!("{MODRINTH_API}/tag/category"),
        "modrinth-categories.json",
        TAG_CACHE_TTL_SECS,
    )?;
    let game_versions_text = fetch_cached(
        &client,
        &format!("{MODRINTH_API}/tag/game_version"),
        "modrinth-game-versions.json",
        TAG_CACHE_TTL_SECS,
    )?;

    let all_categories: Vec<ModrinthCategoryTag> =
        serde_json::from_str(&categories_text).map_err(|err| err.to_string())?;
    let game_versions: Vec<ModrinthGameVersionTag> =
        serde_json::from_str(&game_versions_text).map_err(|err| err.to_string())?;

    let wanted_type = tag_project_type(&normalized);
    let categories = all_categories
        .into_iter()
        .filter(|tag| tag.project_type == wanted_type && tag.header == "categories")
        .collect();

    Ok(ModrinthTags {
        categories,
        game_versions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facets_group_loaders_and_versions_as_or_categories_as_and() {
        let facets = build_search_facets(
            "plugin",
            &["paper".to_string(), "spigot".to_string()],
            &["1.21.1".to_string()],
            &["utility".to_string(), "economy".to_string()],
        );
        let parsed: Vec<Vec<String>> = serde_json::from_str(&facets).unwrap();
        assert_eq!(
            parsed,
            vec![
                vec!["project_type:plugin".to_string()],
                vec![
                    "categories:paper".to_string(),
                    "categories:spigot".to_string()
                ],
                vec!["versions:1.21.1".to_string()],
                vec!["categories:utility".to_string()],
                vec!["categories:economy".to_string()],
            ]
        );
    }

    #[test]
    fn facets_omit_empty_groups() {
        let facets = build_search_facets("modpack", &[], &[], &[]);
        let parsed: Vec<Vec<String>> = serde_json::from_str(&facets).unwrap();
        assert_eq!(parsed, vec![vec!["project_type:modpack".to_string()]]);
    }

    #[test]
    fn search_result_deserializes_and_reserializes_camel_case() {
        let json = r#"{
            "hits": [{
                "project_id": "P7dR8mSH",
                "slug": "fabric-api",
                "title": "Fabric API",
                "description": "Core library",
                "categories": ["library"],
                "display_categories": ["library"],
                "versions": ["1.21.1"],
                "downloads": 100,
                "follows": 10,
                "icon_url": "https://cdn.modrinth.com/icon.png",
                "author": "modmuss50",
                "date_modified": "2024-01-01T00:00:00Z",
                "server_side": "required"
            }],
            "offset": 0,
            "limit": 20,
            "total_hits": 1
        }"#;
        let result: ModrinthSearchResult = serde_json::from_str(json).unwrap();
        assert_eq!(result.hits.len(), 1);
        assert_eq!(result.hits[0].project_id, "P7dR8mSH");

        let out = serde_json::to_string(&result).unwrap();
        assert!(out.contains("\"projectId\""));
        assert!(out.contains("\"totalHits\""));
        assert!(!out.contains("project_id"));
    }

    #[test]
    fn version_entry_prefers_primary_file() {
        let json = r#"{
            "id": "v1",
            "project_id": "p1",
            "name": "WorldEdit 7.3",
            "version_number": "7.3.0",
            "game_versions": ["1.21"],
            "loaders": ["paper"],
            "version_type": "release",
            "date_published": "2024-01-01T00:00:00Z",
            "downloads": 5,
            "files": [
                {"url": "https://cdn.modrinth.com/a.jar", "filename": "a.jar", "primary": false, "size": 1, "hashes": {"sha512": "aa"}},
                {"url": "https://cdn.modrinth.com/b.jar", "filename": "b.jar", "primary": true, "size": 2, "hashes": {"sha512": "bb"}}
            ]
        }"#;
        let raw: ModrinthVersionRaw = serde_json::from_str(json).unwrap();
        let entry = to_version_entry(raw).unwrap();
        assert_eq!(entry.file_name, "b.jar");
        assert_eq!(entry.sha512.as_deref(), Some("bb"));
    }

    #[test]
    fn version_without_files_is_dropped() {
        let json = r#"{
            "id": "v1", "project_id": "p1", "name": "x", "version_number": "1",
            "game_versions": [], "loaders": [], "version_type": "release",
            "date_published": "", "downloads": 0, "files": []
        }"#;
        let raw: ModrinthVersionRaw = serde_json::from_str(json).unwrap();
        assert!(to_version_entry(raw).is_none());
    }

    #[test]
    fn plugin_and_datapack_tags_use_mod_namespace() {
        assert_eq!(tag_project_type("plugin"), "mod");
        assert_eq!(tag_project_type("datapack"), "mod");
        assert_eq!(tag_project_type("mod"), "mod");
        assert_eq!(tag_project_type("modpack"), "modpack");
    }
}
