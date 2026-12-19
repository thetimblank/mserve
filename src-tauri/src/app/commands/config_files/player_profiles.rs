//! `resolve_player_profiles`: the name → UUID lookup behind adding a row to
//! ops.json, whitelist.json or banned-players.json by name.

use super::super::super::support::{
    MojangProfileApi, ResolvedPlayerProfile, resolve_player_profiles as resolve,
};
use super::super::run_blocking;
use std::path::PathBuf;

/// More names than any one save needs; keeps a runaway call off Mojang's API.
const MAX_NAMES: usize = 200;

/// The canonical name + dashed UUID for each name, in order: the server's
/// usercache, the offline UUID (offline server not behind a forwarding proxy),
/// then Mojang. Each name carries its own status, so one unknown or a failed
/// lookup does not fail the others.
#[tauri::command]
pub(in crate::app) async fn resolve_player_profiles(
    directory: String,
    names: Vec<String>,
) -> Result<Vec<ResolvedPlayerProfile>, String> {
    let directory = PathBuf::from(directory.trim());
    if !directory.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }
    if names.len() > MAX_NAMES {
        return Err(format!("Look up at most {MAX_NAMES} names at once."));
    }
    run_blocking(move || Ok(resolve(&directory, &names, &MojangProfileApi))).await
}
