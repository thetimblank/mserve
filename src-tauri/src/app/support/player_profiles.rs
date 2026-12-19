//! Turns player names into the canonical name + UUID the player-list files
//! (ops.json, whitelist.json, banned-players.json) need, so a row can be added
//! by name alone.
//!
//! Sources, in order:
//! 1. The server's `usercache.json`: the players it has already seen, with the
//!    UUIDs it really uses.
//! 2. The offline UUID (`UUID.nameUUIDFromBytes("OfflinePlayer:" + name)`), when
//!    the server runs with `online-mode=false` and is not a backend behind a
//!    forwarding proxy (a forwarded backend gets the proxy's online UUIDs).
//! 3. The Mojang profile API, through a [`ProfileApi`] so tests never hit the
//!    network.

use super::download::http_client;
use super::players::is_valid_player_name;
use super::proxy_config::yaml_scalar;
use super::server_properties::read_raw_property;
use md5::{Digest, Md5};
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

/// Mojang's bulk name lookup (the one the game server's authlib uses). It takes
/// at most 10 names per request and leaves unknown names out of the reply.
const MOJANG_BULK_LOOKUP_URL: &str =
    "https://api.minecraftservices.com/minecraft/profile/lookup/bulk/byname";
const MOJANG_NAMES_PER_REQUEST: usize = 10;
const MOJANG_TIMEOUT: Duration = Duration::from_secs(15);

/// Where a resolved profile came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(in crate::app) enum ProfileSource {
    Usercache,
    Offline,
    Mojang,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(in crate::app) enum ProfileStatus {
    Found,
    /// No account has this name.
    Unknown,
    /// Not a name Minecraft accepts.
    Invalid,
    /// Mojang could not be asked (network error, rate limit, outage).
    LookupFailed,
}

/// One answer per requested name, in the order asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct ResolvedPlayerProfile {
    /// The name as it was asked for.
    pub query: String,
    pub status: ProfileStatus,
    /// The canonical spelling, when found.
    pub name: Option<String>,
    /// Dashed UUID, when found.
    pub uuid: Option<String>,
    pub source: Option<ProfileSource>,
    /// A user-readable reason, when not found.
    pub error: Option<String>,
}

/// A name and its undashed or dashed UUID, as an API returns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) struct ProfileMatch {
    pub name: String,
    pub uuid: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) enum ProfileApiError {
    RateLimited,
    Unavailable,
}

impl ProfileApiError {
    fn message(&self) -> &'static str {
        match self {
            Self::RateLimited => {
                "Mojang is limiting name lookups right now. Wait a minute, then save again."
            }
            Self::Unavailable => {
                "Couldn't reach Mojang to look up this name. Check your internet connection, then save again."
            }
        }
    }
}

/// Looks names up in a profile service. Unknown names are simply missing from
/// the result; an `Err` means the service could not answer at all.
pub(in crate::app) trait ProfileApi {
    fn lookup(&self, names: &[String]) -> Result<Vec<ProfileMatch>, ProfileApiError>;
}

/// The live Mojang API.
pub(in crate::app) struct MojangProfileApi;

impl ProfileApi for MojangProfileApi {
    fn lookup(&self, names: &[String]) -> Result<Vec<ProfileMatch>, ProfileApiError> {
        #[derive(serde::Deserialize)]
        struct Entry {
            id: String,
            name: String,
        }

        let client = http_client(MOJANG_TIMEOUT).map_err(|_| ProfileApiError::Unavailable)?;
        let body = serde_json::to_string(names).map_err(|_| ProfileApiError::Unavailable)?;
        let response = client
            .post(MOJANG_BULK_LOOKUP_URL)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .map_err(|_| ProfileApiError::Unavailable)?;
        let status = response.status();
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            return Err(ProfileApiError::RateLimited);
        }
        if status == reqwest::StatusCode::NO_CONTENT || status == reqwest::StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        if !status.is_success() {
            return Err(ProfileApiError::Unavailable);
        }
        let text = response.text().map_err(|_| ProfileApiError::Unavailable)?;
        let entries: Vec<Entry> =
            serde_json::from_str(&text).map_err(|_| ProfileApiError::Unavailable)?;
        Ok(entries
            .into_iter()
            .map(|entry| ProfileMatch {
                name: entry.name,
                uuid: entry.id,
            })
            .collect())
    }
}

/// Resolves each of `names` for the server in `directory`. Never fails as a
/// whole: every name gets its own status.
pub(in crate::app) fn resolve_player_profiles(
    directory: &Path,
    names: &[String],
    api: &dyn ProfileApi,
) -> Vec<ResolvedPlayerProfile> {
    let usercache = read_usercache(directory);
    let use_offline_uuids = !is_online_mode(directory) && !is_behind_forwarding_proxy(directory);

    // Answers by lowercased name; names are case-insensitive to Minecraft.
    let mut answers: HashMap<String, ResolvedPlayerProfile> = HashMap::new();
    let mut remote: Vec<String> = Vec::new();

    for raw in names {
        let query = raw.trim().to_string();
        let key = query.to_ascii_lowercase();
        if answers.contains_key(&key) || remote.iter().any(|name| name.eq_ignore_ascii_case(&key)) {
            continue;
        }
        if !is_valid_player_name(&query) {
            answers.insert(
                key,
                not_found(&query, ProfileStatus::Invalid, invalid_message(&query)),
            );
            continue;
        }
        if let Some(found) = usercache.get(&key) {
            answers.insert(key, found_profile(&query, found, ProfileSource::Usercache));
        } else if use_offline_uuids {
            let offline = ProfileMatch {
                name: query.clone(),
                uuid: offline_player_uuid(&query),
            };
            answers.insert(key, found_profile(&query, &offline, ProfileSource::Offline));
        } else {
            remote.push(query);
        }
    }

    let mut failure: Option<ProfileApiError> = None;
    for chunk in remote.chunks(MOJANG_NAMES_PER_REQUEST) {
        let result = match &failure {
            Some(err) => Err(err.clone()),
            None => api.lookup(chunk),
        };
        match result {
            Ok(matches) => {
                for query in chunk {
                    let found = matches
                        .iter()
                        .find(|candidate| candidate.name.eq_ignore_ascii_case(query))
                        .and_then(|candidate| {
                            Some(ProfileMatch {
                                name: candidate.name.clone(),
                                uuid: dashed_uuid(&candidate.uuid)?,
                            })
                        });
                    let answer = match found {
                        Some(found) => found_profile(query, &found, ProfileSource::Mojang),
                        None => not_found(
                            query,
                            ProfileStatus::Unknown,
                            format!("No Minecraft account named {query}."),
                        ),
                    };
                    answers.insert(query.to_ascii_lowercase(), answer);
                }
            }
            Err(err) => {
                for query in chunk {
                    answers.insert(
                        query.to_ascii_lowercase(),
                        not_found(
                            query,
                            ProfileStatus::LookupFailed,
                            err.message().to_string(),
                        ),
                    );
                }
                failure = Some(err);
            }
        }
    }

    names
        .iter()
        .map(|raw| {
            let query = raw.trim();
            let mut answer = answers
                .get(&query.to_ascii_lowercase())
                .cloned()
                .unwrap_or_else(|| {
                    not_found(query, ProfileStatus::Invalid, invalid_message(query))
                });
            answer.query = raw.clone();
            answer
        })
        .collect()
}

fn invalid_message(query: &str) -> String {
    if query.is_empty() {
        "Enter a player name.".to_string()
    } else {
        format!("{query} isn't a valid Minecraft name (1–16 letters, digits or underscores).")
    }
}

fn found_profile(
    query: &str,
    found: &ProfileMatch,
    source: ProfileSource,
) -> ResolvedPlayerProfile {
    ResolvedPlayerProfile {
        query: query.to_string(),
        status: ProfileStatus::Found,
        name: Some(found.name.clone()),
        uuid: Some(found.uuid.clone()),
        source: Some(source),
        error: None,
    }
}

fn not_found(query: &str, status: ProfileStatus, error: String) -> ResolvedPlayerProfile {
    ResolvedPlayerProfile {
        query: query.to_string(),
        status,
        name: None,
        uuid: None,
        source: None,
        error: Some(error),
    }
}

/// The UUID an offline-mode server gives `name`: Java's
/// `UUID.nameUUIDFromBytes("OfflinePlayer:" + name)`, an MD5 (version 3) UUID.
pub(in crate::app) fn offline_player_uuid(name: &str) -> String {
    let mut bytes: [u8; 16] = Md5::digest(format!("OfflinePlayer:{name}").as_bytes()).into();
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    uuid::Uuid::from_bytes(bytes).hyphenated().to_string()
}

/// `uuid` in the dashed lowercase form, from a dashed or undashed one.
fn dashed_uuid(uuid: &str) -> Option<String> {
    uuid::Uuid::try_parse(uuid.trim())
        .ok()
        .map(|uuid| uuid.hyphenated().to_string())
}

/// The server's `usercache.json`, keyed by lowercased name. The first entry of a
/// name wins (the server writes the most recent first). Unreadable means empty.
fn read_usercache(directory: &Path) -> HashMap<String, ProfileMatch> {
    let Ok(text) = fs::read_to_string(directory.join("usercache.json")) else {
        return HashMap::new();
    };
    let Ok(serde_json::Value::Array(entries)) =
        serde_json::from_str::<serde_json::Value>(text.trim_start_matches('\u{feff}'))
    else {
        return HashMap::new();
    };
    let mut cache = HashMap::new();
    for entry in entries {
        let (Some(name), Some(uuid)) = (
            entry.get("name").and_then(|value| value.as_str()),
            entry
                .get("uuid")
                .and_then(|value| value.as_str())
                .and_then(dashed_uuid),
        ) else {
            continue;
        };
        cache
            .entry(name.to_ascii_lowercase())
            .or_insert_with(|| ProfileMatch {
                name: name.to_string(),
                uuid,
            });
    }
    cache
}

/// Whether the server checks accounts with Mojang. A missing key is the
/// default (on); any present value but `true` is off, as the server reads it.
fn is_online_mode(directory: &Path) -> bool {
    read_raw_property(directory, "online-mode")
        .is_none_or(|value| value.trim().eq_ignore_ascii_case("true"))
}

/// Whether the server takes player identities from a proxy (Velocity modern
/// forwarding or BungeeCord IP forwarding). Such a backend runs with
/// `online-mode=false` but sees the players' online UUIDs. Read from the
/// server's own config, which is what decides it, and which mserve's network
/// setup writes too:
/// - Paper: `config/paper-global.yml` `proxies.velocity.enabled`, or the
///   pre-1.19 `paper.yml` `settings.velocity-support.enabled`.
/// - Spigot and forks: `spigot.yml` `settings.bungeecord`.
/// - Fabric: an active FabricProxy-Lite jar in `mods/`.
fn is_behind_forwarding_proxy(directory: &Path) -> bool {
    let yaml_true = |relative: &str, path: &[&str]| {
        fs::read_to_string(directory.join(relative))
            .ok()
            .and_then(|text| yaml_path_value(&text, path).map(str::to_string))
            .is_some_and(|value| value.eq_ignore_ascii_case("true"))
    };
    if yaml_true(
        "config/paper-global.yml",
        &["proxies", "velocity", "enabled"],
    ) || yaml_true("paper.yml", &["settings", "velocity-support", "enabled"])
        || yaml_true("spigot.yml", &["settings", "bungeecord"])
    {
        return true;
    }
    fs::read_dir(directory.join("mods")).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            name.ends_with(".jar") && name.contains("fabricproxy")
        })
    })
}

/// The one-line scalar at `path` (nested block-style keys) in YAML `text`.
/// Covers the block style Bukkit, Spigot and Paper write, which saves a YAML
/// parser for a few booleans.
fn yaml_path_value<'a>(text: &'a str, path: &[&str]) -> Option<&'a str> {
    // (indent, key) of the mappings that enclose the current line.
    let mut stack: Vec<(usize, &str)> = Vec::new();
    for line in text.trim_start_matches('\u{feff}').lines() {
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('-') {
            continue;
        }
        let indent = line.len() - trimmed.len();
        let Some((key, value)) = trimmed.split_once(':') else {
            continue;
        };
        let key = yaml_scalar(key);
        while stack.last().is_some_and(|(depth, _)| *depth >= indent) {
            stack.pop();
        }
        stack.push((indent, key));
        if stack.len() == path.len() && stack.iter().map(|(_, key)| *key).eq(path.iter().copied()) {
            let value = yaml_scalar(value);
            return (!value.is_empty()).then_some(value);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A profile API with canned answers that records what it was asked.
    struct FakeApi {
        known: Vec<(&'static str, &'static str)>,
        error: Option<ProfileApiError>,
        calls: RefCell<Vec<Vec<String>>>,
    }

    impl FakeApi {
        fn knowing(known: Vec<(&'static str, &'static str)>) -> Self {
            Self {
                known,
                error: None,
                calls: RefCell::new(Vec::new()),
            }
        }

        fn failing(error: ProfileApiError) -> Self {
            Self {
                known: Vec::new(),
                error: Some(error),
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl ProfileApi for FakeApi {
        fn lookup(&self, names: &[String]) -> Result<Vec<ProfileMatch>, ProfileApiError> {
            self.calls.borrow_mut().push(names.to_vec());
            if let Some(err) = &self.error {
                return Err(err.clone());
            }
            Ok(self
                .known
                .iter()
                .filter(|(name, _)| names.iter().any(|asked| asked.eq_ignore_ascii_case(name)))
                .map(|(name, uuid)| ProfileMatch {
                    name: name.to_string(),
                    uuid: uuid.to_string(),
                })
                .collect())
        }
    }

    const NOTCH_ONLINE: &str = "069a79f444e94726a5befca90e38aaf5";
    const NOTCH_ONLINE_DASHED: &str = "069a79f4-44e9-4726-a5be-fca90e38aaf5";

    fn server(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (path, content) in files {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        dir
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn offline_uuid_matches_javas_name_uuid_from_bytes() {
        // Reference: Java UUID.nameUUIDFromBytes("OfflinePlayer:Notch".getBytes(UTF_8)).
        assert_eq!(
            offline_player_uuid("Notch"),
            "b50ad385-829d-3141-a216-7e7d7539ba7f"
        );
    }

    #[test]
    fn usercache_hit_wins_and_keeps_the_cached_spelling() {
        let dir = server(&[(
            "usercache.json",
            r#"[{"name":"Notch","uuid":"069a79f4-44e9-4726-a5be-fca90e38aaf5","expiresOn":"2027-01-01 00:00:00 +0000"}]"#,
        )]);
        let api = FakeApi::knowing(vec![]);
        let result = resolve_player_profiles(dir.path(), &names(&["notch"]), &api);
        assert_eq!(result[0].status, ProfileStatus::Found);
        assert_eq!(result[0].name.as_deref(), Some("Notch"));
        assert_eq!(result[0].uuid.as_deref(), Some(NOTCH_ONLINE_DASHED));
        assert_eq!(result[0].source, Some(ProfileSource::Usercache));
        assert_eq!(result[0].query, "notch");
        assert!(
            api.calls.borrow().is_empty(),
            "no network for a cached name"
        );
    }

    #[test]
    fn offline_server_gets_the_offline_uuid_without_the_network() {
        let dir = server(&[("server.properties", "online-mode=false\n")]);
        let api = FakeApi::knowing(vec![("Notch", NOTCH_ONLINE)]);
        let result = resolve_player_profiles(dir.path(), &names(&["Notch"]), &api);
        assert_eq!(result[0].source, Some(ProfileSource::Offline));
        assert_eq!(
            result[0].uuid.as_deref(),
            Some("b50ad385-829d-3141-a216-7e7d7539ba7f")
        );
        assert!(api.calls.borrow().is_empty());
    }

    #[test]
    fn empty_online_mode_reads_as_off_like_the_server() {
        let dir = server(&[("server.properties", "online-mode=\n")]);
        let api = FakeApi::knowing(vec![]);
        let result = resolve_player_profiles(dir.path(), &names(&["Steve"]), &api);
        assert_eq!(result[0].source, Some(ProfileSource::Offline));
    }

    #[test]
    fn forwarded_backend_skips_the_offline_uuid() {
        let cases: [(&str, &str); 4] = [
            (
                "config/paper-global.yml",
                "_version: 29\nproxies:\n  bungee-cord:\n    online-mode: true\n  velocity:\n    enabled: true\n    online-mode: true\n    secret: 'abc'\n",
            ),
            (
                "spigot.yml",
                "settings:\n  debug: false\n  bungeecord: true\n",
            ),
            (
                "paper.yml",
                "settings:\n  velocity-support:\n    enabled: true\n",
            ),
            ("mods/FabricProxy-Lite-2.9.0.jar", ""),
        ];
        for (path, content) in cases {
            let dir = server(&[
                ("server.properties", "online-mode=false\n"),
                (path, content),
            ]);
            let api = FakeApi::knowing(vec![("Notch", NOTCH_ONLINE)]);
            let result = resolve_player_profiles(dir.path(), &names(&["Notch"]), &api);
            assert_eq!(result[0].source, Some(ProfileSource::Mojang), "{path}");
            assert_eq!(
                result[0].uuid.as_deref(),
                Some(NOTCH_ONLINE_DASHED),
                "{path}"
            );
        }
    }

    #[test]
    fn disabled_forwarding_keeps_the_offline_uuid() {
        let dir = server(&[
            ("server.properties", "online-mode=false\n"),
            (
                "config/paper-global.yml",
                "proxies:\n  bungee-cord:\n    online-mode: true\n  velocity:\n    enabled: false\n",
            ),
            ("spigot.yml", "settings:\n  bungeecord: false\n"),
        ]);
        let api = FakeApi::knowing(vec![]);
        let result = resolve_player_profiles(dir.path(), &names(&["Notch"]), &api);
        assert_eq!(result[0].source, Some(ProfileSource::Offline));
    }

    #[test]
    fn online_server_asks_mojang_and_dashes_the_uuid() {
        let dir = server(&[("server.properties", "online-mode=true\n")]);
        let api = FakeApi::knowing(vec![("Notch", NOTCH_ONLINE)]);
        let result = resolve_player_profiles(dir.path(), &names(&["NOTCH", "notch"]), &api);
        assert_eq!(result.len(), 2);
        for answer in &result {
            assert_eq!(answer.name.as_deref(), Some("Notch"));
            assert_eq!(answer.uuid.as_deref(), Some(NOTCH_ONLINE_DASHED));
            assert_eq!(answer.source, Some(ProfileSource::Mojang));
        }
        assert_eq!(result[1].query, "notch");
        assert_eq!(*api.calls.borrow(), vec![names(&["NOTCH"])], "asked once");
    }

    #[test]
    fn unknown_name_reads_as_no_account() {
        let dir = server(&[]);
        let api = FakeApi::knowing(vec![("Notch", NOTCH_ONLINE)]);
        let result = resolve_player_profiles(dir.path(), &names(&["Notch", "nobody_here"]), &api);
        assert_eq!(result[0].status, ProfileStatus::Found);
        assert_eq!(result[1].status, ProfileStatus::Unknown);
        assert_eq!(
            result[1].error.as_deref(),
            Some("No Minecraft account named nobody_here.")
        );
    }

    #[test]
    fn network_errors_are_not_reported_as_unknown_names() {
        for (error, needle) in [
            (ProfileApiError::Unavailable, "Couldn't reach Mojang"),
            (ProfileApiError::RateLimited, "limiting name lookups"),
        ] {
            let dir = server(&[]);
            let api = FakeApi::failing(error);
            let result = resolve_player_profiles(dir.path(), &names(&["Notch"]), &api);
            assert_eq!(result[0].status, ProfileStatus::LookupFailed);
            assert!(result[0].error.as_deref().unwrap().contains(needle));
            assert!(!result[0].error.as_deref().unwrap().contains('\u{2014}'));
        }
    }

    #[test]
    fn invalid_names_never_reach_the_network() {
        let dir = server(&[]);
        let api = FakeApi::knowing(vec![]);
        let result = resolve_player_profiles(
            dir.path(),
            &names(&["", "has space", "abcdefghijklmnopq"]),
            &api,
        );
        assert!(
            result
                .iter()
                .all(|answer| answer.status == ProfileStatus::Invalid)
        );
        assert_eq!(result[0].error.as_deref(), Some("Enter a player name."));
        assert!(api.calls.borrow().is_empty());
    }

    #[test]
    fn mojang_is_asked_ten_names_at_a_time_and_a_failure_fails_the_rest() {
        let dir = server(&[]);
        let many: Vec<String> = (0..12).map(|index| format!("player{index}")).collect();
        let api = FakeApi::knowing(vec![]);
        resolve_player_profiles(dir.path(), &many, &api);
        let sizes: Vec<usize> = api.calls.borrow().iter().map(Vec::len).collect();
        assert_eq!(sizes, vec![10, 2]);

        let api = FakeApi::failing(ProfileApiError::RateLimited);
        let result = resolve_player_profiles(dir.path(), &many, &api);
        assert_eq!(api.calls.borrow().len(), 1, "stops after the first failure");
        assert!(
            result
                .iter()
                .all(|answer| answer.status == ProfileStatus::LookupFailed)
        );
    }

    #[test]
    fn yaml_path_value_reads_nested_block_keys() {
        let text = "# comment\nproxies:\n  bungee-cord:\n    online-mode: true\n  velocity:\n    enabled: \"true\" # on\nother:\n  enabled: false\n";
        assert_eq!(
            yaml_path_value(text, &["proxies", "velocity", "enabled"]),
            Some("true")
        );
        assert_eq!(yaml_path_value(text, &["proxies", "enabled"]), None);
        assert_eq!(yaml_path_value(text, &["other", "enabled"]), Some("false"));
        assert_eq!(yaml_path_value(text, &["proxies"]), None);
    }
}
