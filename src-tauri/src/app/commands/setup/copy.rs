//! Importing a copy of a server's folder: it carries the original's identity
//! (BUG-081).

use crate::app::support::{
    generate_server_id, hosting_choice_after_tunnel_toggle, patch_mserve_json,
    renew_rcon_credentials,
};
use crate::app::{ListedServer, SyncedMserveConfig};
use serde_json::json;
use std::path::Path;

/// Whether another listed server, whose folder is still there, has `id`. The
/// folder being imported is then a copy of it, not that server after a move.
pub(super) fn is_copy_of_listed_server(listed: &[ListedServer], id: &str, imported: &Path) -> bool {
    let imported = dunce::canonicalize(imported).ok();
    listed.iter().any(|server| {
        let other = Path::new(server.directory.trim());
        server.id == id && other.is_dir() && dunce::canonicalize(other).ok() != imported
    })
}

/// Gives a copied server what it must not share with the original: a new id
/// (telemetry and networks go by it), no claim on the original's playit tunnel,
/// and its own RCON port and password. Returns the id, and a note for the user
/// when a setting of theirs was turned off.
pub(super) fn separate_copy(
    directory: &Path,
    config: &SyncedMserveConfig,
) -> Result<(String, Option<String>), String> {
    // First, so a failure leaves the id in place and importing again retries.
    if config.rcon_enabled {
        renew_rcon_credentials(directory)?;
    }

    let id = generate_server_id();
    let mut updates = vec![
        ("id", json!(id)),
        ("tunnel_id", json!(null)),
        ("tunnel_address", json!(null)),
    ];
    let mut notice = None;
    // Left on, a start would take over the original's tunnel by port or name.
    if config.tunnel_enabled {
        updates.push(("tunnel_enabled", json!(false)));
        if let Some(choice) = hosting_choice_after_tunnel_toggle(
            config.hosting_choice.as_deref(),
            false,
            config.upnp_enabled,
        ) {
            updates.push(("hosting_choice", json!(choice)));
        }
        notice = Some(
            "Tunneling is off for this copy, because the original server uses that tunnel. Turn it on again to give the copy its own."
                .to_string(),
        );
    }
    patch_mserve_json(directory, &updates)?;

    Ok((id, notice))
}
