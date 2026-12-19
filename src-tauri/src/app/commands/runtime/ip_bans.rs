//! The players panel's IP bans: `ban-ip <name>` for an online player, noting
//! which addresses it banned (see `support/ip_bans.rs`), and `pardon-ip <ip>`.

use super::Processes;
use super::console::send_list_command_blocking;
use crate::app::RuntimeState;
use crate::app::commands::run_blocking;
use crate::app::support::{
    forget_ip_ban_name, get_runtime_config, is_valid_player_name, new_banned_ips, read_banned_ips,
    record_ip_ban_name,
};
use std::collections::HashSet;
use std::net::IpAddr;
use std::path::Path;
use std::time::{Duration, Instant};
use tauri::State;

/// How long to wait for the server to write the new ban to `banned-ips.json`.
/// Over RCON the file is written before the reply; through the console the
/// command runs on the server's next tick.
const BAN_FILE_WAIT: Duration = Duration::from_secs(3);
const BAN_FILE_POLL: Duration = Duration::from_millis(100);

/// Why Ban IP is refused for a server whose tunnel is on: playit.gg players
/// reach the server through the in-process agent, so they all share its address.
const TUNNEL_REFUSAL: &str = "Ban IP doesn't work while the playit.gg tunnel is on: every player who joins through it shares one address, so it would ban all of them. Use Ban instead.";

/// Bans the address `player` is connected from and notes it with their name.
/// Returns the addresses the ban added: none when the address was already
/// banned (or the server didn't write the file in time).
///
/// A loopback address is the tunnel, a proxy on this machine or someone playing
/// on it, and banning it would lock out everyone who connects that way: such a
/// ban is lifted again at once and reported as an error.
fn ban_player_ip_blocking(
    directory: &str,
    player: &str,
    processes: &Processes,
    wait: Duration,
) -> Result<Vec<String>, String> {
    let player = player.trim();
    if !is_valid_player_name(player) {
        return Err("That is not a valid player name.".to_string());
    }
    let path = Path::new(directory);
    if get_runtime_config(path).is_ok_and(|config| config.tunnel_enabled) {
        return Err(TUNNEL_REFUSAL.to_string());
    }
    let before: HashSet<String> = read_banned_ips(path).into_iter().collect();
    send_list_command_blocking(directory, &format!("ban-ip {player}"), processes)
        .map_err(|err| format!("Could not ban {player}'s IP address: {err}"))?;

    let deadline = Instant::now() + wait;
    let added = loop {
        let added = new_banned_ips(path, &before);
        if !added.is_empty() || Instant::now() >= deadline {
            break added;
        }
        std::thread::sleep(BAN_FILE_POLL);
    };

    let shared: Vec<&String> = added.iter().filter(|ip| is_shared_address(ip)).collect();
    if !shared.is_empty() {
        for ip in &shared {
            let _ = send_list_command_blocking(directory, &format!("pardon-ip {ip}"), processes);
        }
        return Err(format!(
            "{player} connects from this computer's own address (through a tunnel, a proxy or a local game), so banning it would lock out everyone who connects that way. mserve lifted that IP ban again. Use Ban instead."
        ));
    }

    // One ban-ip bans one address. More than one new address means another ban
    // landed meanwhile, and which one is the player's is unknown: none is named.
    if let [ip] = added.as_slice()
        && let Err(err) = record_ip_ban_name(path, ip, player)
    {
        // The ban itself worked: a failed note only costs the name in the list.
        eprintln!("[Server] Could not note who IP ban {ip} was for: {err}");
    }
    Ok(added)
}

/// An address many players can share on this machine: loopback, or unspecified.
fn is_shared_address(ip: &str) -> bool {
    ip.parse::<IpAddr>()
        .is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified())
}

/// Lifts an IP ban (`pardon-ip <ip>`) and forgets who it was for.
fn pardon_player_ip_blocking(
    directory: &str,
    ip: &str,
    processes: &Processes,
) -> Result<(), String> {
    let ip = ip.trim();
    if ip.parse::<IpAddr>().is_err() {
        return Err("That is not a valid IP address.".to_string());
    }
    send_list_command_blocking(directory, &format!("pardon-ip {ip}"), processes)
        .map_err(|err| format!("Could not unban the IP address: {err}"))?;
    forget_ip_ban_name(Path::new(directory), ip);
    Ok(())
}

/// Bans an online player's IP address from the players panel. Returns the
/// addresses the ban added.
#[tauri::command]
pub(in crate::app) async fn ban_player_ip(
    directory: String,
    player: String,
    state: State<'_, RuntimeState>,
) -> Result<Vec<String>, String> {
    let processes = state.processes.clone();
    run_blocking(move || ban_player_ip_blocking(&directory, &player, &processes, BAN_FILE_WAIT))
        .await
}

/// Unbans an IP address from the players panel.
#[tauri::command]
pub(in crate::app) async fn pardon_player_ip(
    directory: String,
    ip: String,
    state: State<'_, RuntimeState>,
) -> Result<(), String> {
    let processes = state.processes.clone();
    run_blocking(move || pardon_player_ip_blocking(&directory, &ip, &processes)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::commands::runtime::new_runtime;
    use crate::app::support::testkit::{FakeMinecraftServer, FakeServerConfig};
    use crate::app::support::{RconSession, server_key};
    use crate::app::{LifecycleState, RconConfig, RuntimeServerConfig};
    use std::collections::HashMap;
    use std::fs;
    use std::sync::{Arc, Mutex};

    fn online_over_rcon(directory: &Path, server: &FakeMinecraftServer) -> Processes {
        let directory = directory.to_string_lossy().to_string();
        let key = server_key(&directory);
        let mut runtime = new_runtime(
            directory,
            &key,
            &RuntimeServerConfig::default(),
            "127.0.0.1".to_string(),
            25565,
            1,
            LifecycleState::Online,
        );
        runtime.rcon = Some(RconSession::new(
            "127.0.0.1",
            RconConfig {
                port: server.rcon_port.unwrap(),
                password: "secret".to_string(),
            },
        ));
        Arc::new(Mutex::new(HashMap::from([(key, runtime)])))
    }

    fn write_banned_ips(directory: &Path, ips: &[&str]) {
        let entries: Vec<_> = ips
            .iter()
            .map(|ip| serde_json::json!({ "ip": ip, "source": "Server" }))
            .collect();
        fs::write(
            directory.join("banned-ips.json"),
            serde_json::to_string(&entries).unwrap(),
        )
        .unwrap();
    }

    fn ban_names(directory: &Path) -> serde_json::Value {
        let raw = fs::read_to_string(directory.join(".mserve-ip-bans.json")).unwrap();
        serde_json::from_str::<serde_json::Value>(&raw).unwrap()["bans"].clone()
    }

    #[test]
    fn banning_a_players_ip_notes_the_new_address_with_their_name() {
        let server = FakeMinecraftServer::start(FakeServerConfig {
            commands: vec![(
                "ban-ip Steve".to_string(),
                "Banned IP 10.0.0.2: Banned by an operator.".to_string(),
            )],
            ..FakeServerConfig::default()
        });
        let dir = tempfile::tempdir().unwrap();
        write_banned_ips(dir.path(), &["10.0.0.1"]);
        let processes = online_over_rcon(dir.path(), &server);

        // The server writes the file a moment after it took the command.
        let path = dir.path().to_path_buf();
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            write_banned_ips(&path, &["10.0.0.1", "10.0.0.2"]);
        });
        let added = ban_player_ip_blocking(
            &dir.path().to_string_lossy(),
            "Steve",
            &processes,
            Duration::from_secs(5),
        )
        .unwrap();
        writer.join().unwrap();

        assert_eq!(added, ["10.0.0.2"]);
        assert_eq!(
            *server.rcon_commands.lock().unwrap(),
            vec!["ban-ip Steve".to_string()]
        );
        assert_eq!(
            ban_names(dir.path()),
            serde_json::json!({ "10.0.0.2": { "name": "Steve" } })
        );
    }

    #[test]
    fn an_address_that_was_already_banned_adds_nothing() {
        let server = FakeMinecraftServer::start(FakeServerConfig {
            commands: vec![(
                "ban-ip Steve".to_string(),
                "Nothing changed. That IP is already banned".to_string(),
            )],
            ..FakeServerConfig::default()
        });
        let dir = tempfile::tempdir().unwrap();
        write_banned_ips(dir.path(), &["10.0.0.1"]);
        let processes = online_over_rcon(dir.path(), &server);

        let added = ban_player_ip_blocking(
            &dir.path().to_string_lossy(),
            "Steve",
            &processes,
            Duration::from_millis(200),
        )
        .unwrap();

        assert!(added.is_empty());
        assert!(!dir.path().join(".mserve-ip-bans.json").exists());
    }

    #[test]
    fn a_ban_of_this_machines_own_address_is_lifted_again() {
        let server = FakeMinecraftServer::start(FakeServerConfig {
            commands: vec![
                (
                    "ban-ip Steve".to_string(),
                    "Banned IP 127.0.0.1: Banned by an operator.".to_string(),
                ),
                (
                    "pardon-ip 127.0.0.1".to_string(),
                    "Unbanned IP 127.0.0.1".to_string(),
                ),
            ],
            ..FakeServerConfig::default()
        });
        let dir = tempfile::tempdir().unwrap();
        // The server wrote the ban before it replied.
        write_banned_ips(dir.path(), &[]);
        let processes = online_over_rcon(dir.path(), &server);
        let path = dir.path().to_path_buf();
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            write_banned_ips(&path, &["127.0.0.1"]);
        });

        let err = ban_player_ip_blocking(
            &dir.path().to_string_lossy(),
            "Steve",
            &processes,
            Duration::from_secs(5),
        )
        .unwrap_err();
        writer.join().unwrap();

        assert!(err.contains("lifted that IP ban again"), "{err}");
        assert_eq!(
            *server.rcon_commands.lock().unwrap(),
            vec![
                "ban-ip Steve".to_string(),
                "pardon-ip 127.0.0.1".to_string()
            ]
        );
        assert!(!dir.path().join(".mserve-ip-bans.json").exists());
    }

    #[test]
    fn ban_ip_is_refused_while_the_tunnel_is_on() {
        let server = FakeMinecraftServer::start(FakeServerConfig::default());
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("mserve.json"),
            r#"{"id":"srv","file":"server.jar","ram":4.0,"tunnel_enabled":true}"#,
        )
        .unwrap();
        let processes = online_over_rcon(dir.path(), &server);

        let err = ban_player_ip_blocking(
            &dir.path().to_string_lossy(),
            "Steve",
            &processes,
            Duration::ZERO,
        )
        .unwrap_err();

        assert_eq!(err, TUNNEL_REFUSAL);
        assert!(server.rcon_commands.lock().unwrap().is_empty());
    }

    #[test]
    fn a_refused_ban_is_an_error() {
        let server = FakeMinecraftServer::start(FakeServerConfig {
            commands: vec![(
                "ban-ip Steve".to_string(),
                "Invalid IP address or unknown player".to_string(),
            )],
            ..FakeServerConfig::default()
        });
        let dir = tempfile::tempdir().unwrap();
        let processes = online_over_rcon(dir.path(), &server);

        let err = ban_player_ip_blocking(
            &dir.path().to_string_lossy(),
            "Steve",
            &processes,
            Duration::from_millis(200),
        )
        .unwrap_err();
        assert!(err.starts_with("Could not ban Steve's IP address"), "{err}");
    }

    #[test]
    fn unsafe_names_and_addresses_are_never_sent() {
        let server = FakeMinecraftServer::start(FakeServerConfig::default());
        let dir = tempfile::tempdir().unwrap();
        let processes = online_over_rcon(dir.path(), &server);
        let directory = dir.path().to_string_lossy().to_string();

        assert!(
            ban_player_ip_blocking(&directory, "Steve\nop me", &processes, Duration::ZERO).is_err()
        );
        assert!(pardon_player_ip_blocking(&directory, "10.0.0.1\nop me", &processes).is_err());
        assert!(pardon_player_ip_blocking(&directory, "Steve", &processes).is_err());
        assert!(server.rcon_commands.lock().unwrap().is_empty());
    }

    #[test]
    fn unbanning_an_address_forgets_its_name() {
        let server = FakeMinecraftServer::start(FakeServerConfig {
            commands: vec![(
                "pardon-ip 10.0.0.2".to_string(),
                "Unbanned IP 10.0.0.2".to_string(),
            )],
            ..FakeServerConfig::default()
        });
        let dir = tempfile::tempdir().unwrap();
        write_banned_ips(dir.path(), &["10.0.0.2"]);
        record_ip_ban_name(dir.path(), "10.0.0.2", "Steve").unwrap();
        let processes = online_over_rcon(dir.path(), &server);

        pardon_player_ip_blocking(&dir.path().to_string_lossy(), " 10.0.0.2 ", &processes).unwrap();

        assert_eq!(
            *server.rcon_commands.lock().unwrap(),
            vec!["pardon-ip 10.0.0.2".to_string()]
        );
        assert_eq!(ban_names(dir.path()), serde_json::json!({}));
    }
}
