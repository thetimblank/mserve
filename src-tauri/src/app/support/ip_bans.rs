//! Who an IP ban was for. `banned-ips.json` only holds the address, so when
//! mserve bans a player's IP (`ban-ip <name>` from the players panel) it notes
//! the new address with the player's name in the `.mserve-ip-bans.json`
//! sidecar next to `mserve.json`, like `.mserve-content.json`. The players
//! panel then lists "Steve · IP banned" instead of a bare address.
//!
//! The sidecar is mserve's own bookkeeping, not a setting, so it stays out of
//! the synced config structs. `banned-ips.json` stays the source of truth: a
//! name only shows while that same ban (address and `created` time) is listed,
//! so an address unbanned and banned again outside mserve never shows an old name.

use super::core::replace_file;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const IP_BANS_FILE: &str = ".mserve-ip-bans.json";
const BANNED_IPS_FILE: &str = "banned-ips.json";

/// Serializes read-modify-writes of the sidecar.
static IP_BANS_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct NamedBan {
    /// The player the address was banned for.
    name: String,
    /// The ban's `created` in `banned-ips.json`, which tells this ban from a
    /// later one of the same address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    created: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct IpBanNames {
    /// Banned address → who it was banned for.
    #[serde(default)]
    bans: BTreeMap<String, NamedBan>,
}

/// One entry of `banned-ips.json`, with the player's name when mserve made the ban.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct IpBan {
    pub ip: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// One address of `banned-ips.json` and when it was banned.
struct BannedIp {
    ip: String,
    created: Option<String>,
}

fn sidecar_path(directory: &Path) -> PathBuf {
    directory.join(IP_BANS_FILE)
}

fn read_names(directory: &Path) -> IpBanNames {
    fs::read_to_string(sidecar_path(directory))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write_names(directory: &Path, names: &IpBanNames) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(names).map_err(|err| err.to_string())?;
    replace_file(&sidecar_path(directory), &bytes).map_err(|err| err.to_string())
}

/// The entries of `banned-ips.json`, in file order, each address once. A
/// missing or unreadable file reads as empty.
fn read_banned_entries(directory: &Path) -> Vec<BannedIp> {
    let Ok(raw) = fs::read_to_string(directory.join(BANNED_IPS_FILE)) else {
        return Vec::new();
    };
    let Ok(serde_json::Value::Array(entries)) = serde_json::from_str(&raw) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    entries
        .iter()
        .filter_map(|entry| {
            let ip = entry.get("ip")?.as_str()?.trim();
            (!ip.is_empty() && seen.insert(ip.to_string())).then(|| BannedIp {
                ip: ip.to_string(),
                created: entry
                    .get("created")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string),
            })
        })
        .collect()
}

/// The addresses in `banned-ips.json`, in file order.
pub(in crate::app) fn read_banned_ips(directory: &Path) -> Vec<String> {
    read_banned_entries(directory)
        .into_iter()
        .map(|entry| entry.ip)
        .collect()
}

/// Every IP ban of the server, named where mserve made that ban.
pub(in crate::app) fn read_ip_bans(directory: &Path) -> Vec<IpBan> {
    let names = read_names(directory).bans;
    read_banned_entries(directory)
        .into_iter()
        .map(|entry| IpBan {
            name: names
                .get(&entry.ip)
                .filter(|named| named.created == entry.created)
                .map(|named| named.name.clone()),
            ip: entry.ip,
        })
        .collect()
}

/// The addresses in `banned-ips.json` that `before` didn't hold.
pub(in crate::app) fn new_banned_ips(directory: &Path, before: &HashSet<String>) -> Vec<String> {
    read_banned_ips(directory)
        .into_iter()
        .filter(|ip| !before.contains(ip))
        .collect()
}

/// Notes the ban of `ip` as made for `player`, and drops the names of bans no
/// longer listed. Does nothing when `ip` isn't in `banned-ips.json`.
pub(in crate::app) fn record_ip_ban_name(
    directory: &Path,
    ip: &str,
    player: &str,
) -> Result<(), String> {
    let _guard = IP_BANS_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let banned = read_banned_entries(directory);
    let mut names = read_names(directory);
    names.bans.retain(|address, named| {
        banned
            .iter()
            .any(|entry| &entry.ip == address && entry.created == named.created)
    });
    if let Some(entry) = banned.iter().find(|entry| entry.ip == ip) {
        names.bans.insert(
            ip.to_string(),
            NamedBan {
                name: player.to_string(),
                created: entry.created.clone(),
            },
        );
    }
    write_names(directory, &names)
}

/// Forgets the name of an address that was unbanned. Best-effort: a stale name
/// is harmless, since it only shows while that same ban is listed.
pub(in crate::app) fn forget_ip_ban_name(directory: &Path, ip: &str) {
    let _guard = IP_BANS_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut names = read_names(directory);
    if names.bans.remove(ip).is_none() {
        return;
    }
    if let Err(err) = write_names(directory, &names) {
        eprintln!("[Server] Could not update {IP_BANS_FILE}: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes `banned-ips.json` with `(ip, created)` entries.
    fn write_bans(directory: &Path, bans: &[(&str, &str)]) {
        let entries: Vec<_> = bans
            .iter()
            .map(|(ip, created)| {
                serde_json::json!({ "ip": ip, "created": created, "source": "Server", "expires": "forever" })
            })
            .collect();
        fs::write(
            directory.join(BANNED_IPS_FILE),
            serde_json::to_string(&entries).unwrap(),
        )
        .unwrap();
    }

    const MONDAY: &str = "2026-12-14 10:00:00 +0000";
    const FRIDAY: &str = "2026-12-18 10:00:00 +0000";

    fn ban(ip: &str, name: Option<&str>) -> IpBan {
        IpBan {
            ip: ip.to_string(),
            name: name.map(str::to_string),
        }
    }

    #[test]
    fn a_server_without_banned_ips_has_no_ip_bans() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_ip_bans(dir.path()).is_empty());
        fs::write(dir.path().join(BANNED_IPS_FILE), "not json").unwrap();
        assert!(read_ip_bans(dir.path()).is_empty());
    }

    #[test]
    fn only_the_addresses_the_ban_added_are_new() {
        let dir = tempfile::tempdir().unwrap();
        write_bans(dir.path(), &[("10.0.0.1", MONDAY)]);
        let before: HashSet<String> = read_banned_ips(dir.path()).into_iter().collect();

        write_bans(
            dir.path(),
            &[("10.0.0.1", MONDAY), ("10.0.0.2", FRIDAY), ("::1", FRIDAY)],
        );

        assert_eq!(new_banned_ips(dir.path(), &before), ["10.0.0.2", "::1"]);
    }

    #[test]
    fn ip_bans_mserve_made_carry_the_players_name() {
        let dir = tempfile::tempdir().unwrap();
        write_bans(dir.path(), &[("10.0.0.1", MONDAY), ("10.0.0.2", FRIDAY)]);

        record_ip_ban_name(dir.path(), "10.0.0.2", "Steve").unwrap();

        assert!(dir.path().join(IP_BANS_FILE).exists());
        assert_eq!(
            read_ip_bans(dir.path()),
            vec![ban("10.0.0.1", None), ban("10.0.0.2", Some("Steve"))]
        );
    }

    #[test]
    fn a_later_ban_of_the_same_address_made_elsewhere_has_no_name() {
        let dir = tempfile::tempdir().unwrap();
        write_bans(dir.path(), &[("10.0.0.1", MONDAY)]);
        record_ip_ban_name(dir.path(), "10.0.0.1", "Steve").unwrap();

        // Unbanned and banned again from the console: a new `created`.
        write_bans(dir.path(), &[("10.0.0.1", FRIDAY)]);

        assert_eq!(read_ip_bans(dir.path()), vec![ban("10.0.0.1", None)]);
    }

    #[test]
    fn names_of_bans_no_longer_listed_are_pruned() {
        let dir = tempfile::tempdir().unwrap();
        write_bans(dir.path(), &[("10.0.0.1", MONDAY)]);
        record_ip_ban_name(dir.path(), "10.0.0.1", "Steve").unwrap();

        write_bans(dir.path(), &[("10.0.0.2", FRIDAY)]);
        record_ip_ban_name(dir.path(), "10.0.0.2", "Alex").unwrap();

        let names = read_names(dir.path()).bans;
        assert_eq!(names.keys().collect::<Vec<_>>(), ["10.0.0.2"]);
        assert_eq!(names["10.0.0.2"].name, "Alex");
    }

    #[test]
    fn forgetting_an_unbanned_address_removes_its_name() {
        let dir = tempfile::tempdir().unwrap();
        write_bans(dir.path(), &[("10.0.0.1", MONDAY)]);
        record_ip_ban_name(dir.path(), "10.0.0.1", "Steve").unwrap();

        forget_ip_ban_name(dir.path(), "10.0.0.1");

        assert_eq!(read_ip_bans(dir.path()), vec![ban("10.0.0.1", None)]);
        // Nothing to forget: no error.
        forget_ip_ban_name(dir.path(), "10.0.0.9");
    }

    #[test]
    fn an_unnamed_ban_serializes_without_a_name() {
        let value =
            serde_json::to_value(vec![ban("10.0.0.1", None), ban("10.0.0.2", Some("Steve"))])
                .unwrap();
        assert_eq!(
            value,
            serde_json::json!([{ "ip": "10.0.0.1" }, { "ip": "10.0.0.2", "name": "Steve" }])
        );
    }
}
