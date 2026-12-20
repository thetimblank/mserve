//! Console commands, the whitelist reload, the players panel and the Toybox's
//! game rule reads.

use super::Processes;
use super::reservation::is_start_reservation;
use super::stop::{mark_stopping, mark_stopping_if_current};
use crate::app::commands::run_blocking;
use crate::app::support::{
    GameruleReading, OnlinePlayers, RconSession, is_rcon_managed, query_gamerules,
    query_online_players, server_key, state_event, write_stdin_line,
};
use crate::app::{LifecycleState, RuntimeState};
use std::collections::BTreeMap;
use std::path::Path;
use tauri::{Emitter, State};

/// When a console command is a graceful shutdown for this server (see
/// [`shutdown_commands_for`]), the line to send in its place; `None` for any
/// other command. Matches the frontend's `isStopCommand`, and is used so a
/// console-typed stop is recorded as a requested close (no crash, no
/// auto-restart). Proxies take a trailing reason (`end <message>`); game servers
/// only a bare `stop` (or `minecraft:stop` where the provider runs it).
/// Matching ignores case and works on the [`normalize_console_command`] form;
/// the returned line uses the provider's own spelling plus any proxy reason, so
/// `STOP` reaches a case-sensitive vanilla console as `stop` and the server
/// really stops instead of being force-killed later.
fn canonical_stop_command(
    command: &str,
    shutdown_commands: &[&str],
    is_proxy: bool,
) -> Option<String> {
    let command = normalize_console_command(command);
    let word = if is_proxy {
        command.split_whitespace().next().unwrap_or_default()
    } else {
        command
    };
    let canonical = shutdown_commands
        .iter()
        .find(|candidate| candidate.eq_ignore_ascii_case(word))?;
    Some(format!("{canonical}{}", &command[word.len()..]))
}

/// Test shorthand: whether [`canonical_stop_command`] reads it as a stop.
#[cfg(test)]
pub(super) fn is_stop_command(command: &str, shutdown_commands: &[&str], is_proxy: bool) -> bool {
    canonical_stop_command(command, shutdown_commands, is_proxy).is_some()
}

/// The console line as written to the server's stdin: surrounding whitespace
/// and any leading slashes removed, so `/ stop` is sent (and classified) as
/// `stop`.
fn normalize_console_command(command: &str) -> &str {
    command.trim().trim_start_matches('/').trim()
}

/// A console line through the shared command path: stdin when mserve started
/// the server, else its RCON session. A shutdown command is marked as a
/// requested stop. The console and the Toybox scheduler send through it.
pub(in crate::app) fn send_server_command_blocking(
    directory: &str,
    command: &str,
    processes: &Processes,
    app: &tauri::AppHandle,
) -> Result<(), String> {
    if command.trim().is_empty() {
        return Ok(());
    }
    let normalized = normalize_console_command(command).to_string();

    let key = server_key(directory);
    let mut guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
    let runtime = guard
        .get_mut(&key)
        .ok_or_else(|| "Server is not running.".to_string())?;

    // A console shutdown command is a requested shutdown: mark it so the
    // supervisor treats the ensuing exit as intentional (no `crashed`, no
    // auto-restart). It is sent in the provider's spelling (`STOP` as `stop`).
    let stop_line =
        canonical_stop_command(&normalized, runtime.shutdown_commands, runtime.is_proxy);
    let is_stop = stop_line.is_some();
    let line = stop_line.unwrap_or(normalized);

    if let Some(stdin) = runtime.stdin.clone() {
        let event = is_stop.then(|| {
            mark_stopping(runtime);
            state_event(runtime)
        });
        drop(guard);
        if let Some(event) = event {
            let _ = app.emit("server-runtime-state", event);
        }
        return write_stdin_line(&stdin, &line);
    }

    let Some(rcon) = runtime.rcon.clone() else {
        return Err(
            "mserve didn't start this server and can't reach it over RCON (RCON may be off in its settings), so it can't send commands to it."
                .to_string(),
        );
    };
    let generation = runtime.generation;
    drop(guard);
    rcon.run(|client| {
        // Mark before sending: a shutdown command can close the socket before
        // it replies (see `stop_server_blocking`).
        if is_stop {
            mark_stopping_if_current(processes, &key, generation, app);
        }
        client.command(&line)
    })?;
    Ok(())
}

#[tauri::command]
pub(in crate::app) async fn send_server_command(
    directory: String,
    command: String,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<(), String> {
    let processes = state.processes.clone();
    run_blocking(move || send_server_command_blocking(&directory, &command, &processes, &app)).await
}

/// The console command that makes a running server re-read whitelist.json.
const WHITELIST_RELOAD_COMMAND: &str = "whitelist reload";

/// Makes a running game server re-read whitelist.json after mserve saved it. A
/// running server keeps the whitelist in memory: without the reload the edit
/// does nothing, and the next `/whitelist add` writes the old list back over
/// it. Nothing is sent while no JVM runs (offline, crashed, sleeping, or a
/// start that hasn't spawned yet): the server reads the file when it boots.
pub(in crate::app) fn reload_whitelist_blocking(
    directory: &str,
    processes: &Processes,
) -> Result<(), String> {
    let key = server_key(directory);
    let guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
    let Some(runtime) = guard.get(&key) else {
        return Ok(());
    };
    let is_running = matches!(
        runtime.state,
        LifecycleState::Starting
            | LifecycleState::Online
            | LifecycleState::RunningExternal
            | LifecycleState::Stopping
    );
    if !is_running || runtime.is_proxy || is_start_reservation(runtime) {
        return Ok(());
    }

    if let Some(stdin) = runtime.stdin.clone() {
        drop(guard);
        return write_stdin_line(&stdin, WHITELIST_RELOAD_COMMAND);
    }
    let Some(rcon) = runtime.rcon.clone() else {
        return Err("mserve has no console or RCON connection to this server".to_string());
    };
    drop(guard);
    let reply = rcon.command(WHITELIST_RELOAD_COMMAND)?;
    // Vanilla answers "Unknown or incomplete command", Bukkit "Unknown command".
    if reply.to_lowercase().contains("unknown") {
        return Err(format!("the server answered: {}", reply.trim()));
    }
    Ok(())
}

/// How a player list command reached the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum ListCommandDelivery {
    /// Over RCON, and the server's reply says it took it.
    Confirmed,
    /// Written to the console, which gives no reply to check.
    Unconfirmed,
}

/// Sends a command that changes one of the server's player lists (`op`,
/// `ban`, `pardon-ip`…) to a running game server: over RCON when there is a
/// session (its reply says whether the server took it), else through the
/// console of a server mserve started. Only while it is online (or running
/// outside mserve): a starting server may not take RCON yet, and a stopping one
/// may never read the line. Fails when the command can't be sent or the server
/// refused it, so the caller can stage the change for the next start.
pub(in crate::app) fn send_list_command_blocking(
    directory: &str,
    command: &str,
    processes: &Processes,
) -> Result<ListCommandDelivery, String> {
    let key = server_key(directory);
    let guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
    let runtime = guard
        .get(&key)
        .ok_or_else(|| "Server is not running.".to_string())?;
    let is_running = matches!(
        runtime.state,
        LifecycleState::Online | LifecycleState::RunningExternal
    );
    if !is_running || runtime.is_proxy || is_start_reservation(runtime) {
        return Err("The server is not online.".to_string());
    }
    let (rcon, stdin) = (runtime.rcon.clone(), runtime.stdin.clone());
    drop(guard);
    if let Some(rcon) = rcon {
        let reply = rcon.command(command)?;
        if list_command_was_refused(&reply) {
            return Err(format!("the server answered: {}", reply.trim()));
        }
        return Ok(ListCommandDelivery::Confirmed);
    }
    let Some(stdin) = stdin else {
        return Err("mserve has no console or RCON connection to this server".to_string());
    };
    write_stdin_line(&stdin, command).map(|()| ListCommandDelivery::Unconfirmed)
}

/// Whether a reply to a player list command says it did nothing because it
/// couldn't (an unknown command or player, an invalid IP). Only the start of
/// the reply counts: a ban's reply repeats its reason, which may hold any word.
/// "Nothing changed" replies (already an operator, not banned) mean the list
/// already reads that way.
fn list_command_was_refused(reply: &str) -> bool {
    let reply = reply.trim_start().to_lowercase();
    [
        "unknown",
        "that player does not exist",
        "no player was found",
        "invalid",
        "incorrect argument",
    ]
    .iter()
    .any(|refusal| reply.starts_with(refusal))
}

/// The RCON session of a running game server, for the reads the players panel
/// and the Toybox make. `proxy_error` is the refusal for a proxy.
fn game_server_rcon(
    directory: &str,
    processes: &Processes,
    proxy_error: &str,
) -> Result<RconSession, String> {
    let key = server_key(directory);
    let (rcon, is_proxy) = {
        let guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
        let runtime = guard
            .get(&key)
            .ok_or_else(|| "Server is not running.".to_string())?;
        (runtime.rcon.clone(), runtime.is_proxy)
    };
    if is_proxy {
        return Err(proxy_error.to_string());
    }
    rcon.ok_or_else(|| {
        if is_rcon_managed(Path::new(directory)) {
            "RCON isn't set up for this server.".to_string()
        } else {
            "It needs RCON, which is off for this server. Turn on \"Let mserve use RCON\" in Settings > Telemetry & RCON.".to_string()
        }
    })
}

/// Who is online (names, op and whitelist status), read over RCON for the
/// beginner players panel. Proxies are unsupported.
#[tauri::command]
pub(in crate::app) async fn get_online_players(
    directory: String,
    state: State<'_, RuntimeState>,
) -> Result<OnlinePlayers, String> {
    let processes = state.processes.clone();
    run_blocking(move || {
        let rcon = game_server_rcon(&directory, &processes, "Proxies don't have a player list.")?;
        query_online_players(&rcon, Path::new(&directory))
    })
    .await
}

/// The values of the game rules in `names` for the Toybox, read over RCON.
/// Each name may be the 1.21.11+ snake_case one or the older camelCase one;
/// the result is keyed by the name as asked, and a rule the server doesn't
/// have is left out. Proxies are unsupported.
#[tauri::command]
pub(in crate::app) async fn get_gamerules(
    directory: String,
    names: Vec<String>,
    state: State<'_, RuntimeState>,
) -> Result<BTreeMap<String, GameruleReading>, String> {
    let processes = state.processes.clone();
    run_blocking(move || {
        let rcon = game_server_rcon(&directory, &processes, "Proxies don't have game rules.")?;
        query_gamerules(&rcon, &names)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: &[&str] = &["stop"];
    const BUNGEE: &[&str] = &["end"];
    const VELOCITY: &[&str] = &["shutdown", "end", "stop"];
    const BUKKIT: &[&str] = &["stop", "minecraft:stop"];

    #[test]
    fn a_list_command_that_did_nothing_because_it_could_not_is_refused() {
        for reply in [
            "Unknown or incomplete command, see below for error",
            "That player does not exist",
            "Invalid IP address or unknown player",
        ] {
            assert!(list_command_was_refused(reply), "{reply}");
        }
        for reply in [
            "",
            "Made Notch a server operator",
            "Nothing changed. The player already is an operator",
            "Banned Notch: Griefing",
            "Banned Notch: Invalid client, unknown mods",
        ] {
            assert!(!list_command_was_refused(reply), "{reply}");
        }
    }

    #[test]
    fn game_servers_only_stop_on_a_bare_stop() {
        assert!(is_stop_command("stop", GAME, false));
        assert!(is_stop_command("  STOP ", GAME, false));
        assert!(!is_stop_command("stop now", GAME, false));
        assert!(!is_stop_command("end", GAME, false));
    }

    #[test]
    fn bungeecord_stops_on_end_with_optional_reason() {
        // Regression: `end` used to read as an unrequested exit, so the
        // proxy auto-restarted right after the user shut it down.
        assert!(is_stop_command("end", BUNGEE, true));
        assert!(is_stop_command("end Maintenance", BUNGEE, true));
        assert!(!is_stop_command("stop", BUNGEE, true));
    }

    #[test]
    fn velocity_accepts_shutdown_and_its_aliases() {
        assert!(is_stop_command("shutdown", VELOCITY, true));
        assert!(is_stop_command("end", VELOCITY, true));
        assert!(is_stop_command("stop", VELOCITY, true));
        assert!(!is_stop_command("glist", VELOCITY, true));
    }

    #[test]
    fn bukkit_servers_also_stop_on_a_namespaced_stop() {
        // Regression (BUG-020): `minecraft:stop` read as an unrequested exit
        // on Paper, so the server auto-restarted right after the user stopped it.
        assert!(is_stop_command("minecraft:stop", BUKKIT, false));
        assert!(is_stop_command(" Minecraft:STOP ", BUKKIT, false));
        assert!(is_stop_command("//minecraft:stop", BUKKIT, false));
        assert!(is_stop_command("stop", BUKKIT, false));
        assert!(!is_stop_command("minecraft:stop now", BUKKIT, false));
        assert!(!is_stop_command("bukkit:stop", BUKKIT, false));
        assert!(!is_stop_command("minecraft:", BUKKIT, false));
    }

    #[test]
    fn vanilla_and_modded_servers_ignore_a_namespaced_stop() {
        // They reject `minecraft:stop`, so marking it stopping would get the
        // still-running server force-killed after the stop grace.
        assert!(!is_stop_command("minecraft:stop", GAME, false));
        assert!(!is_stop_command("minecraft:end", BUNGEE, true));
    }

    #[test]
    fn stop_matching_ignores_case_slashes_and_padding() {
        assert!(is_stop_command("STOP", GAME, false));
        assert!(is_stop_command("/stop", GAME, false));
        assert!(is_stop_command("/ stop", GAME, false));
        assert!(is_stop_command(" // Stop ", GAME, false));
        assert!(is_stop_command("/ END Maintenance", BUNGEE, true));
    }

    #[test]
    fn stop_commands_are_sent_in_the_providers_spelling() {
        // A case-sensitive vanilla console rejects `STOP`; sending it as typed
        // left the server running until it was force-killed.
        assert_eq!(
            canonical_stop_command("STOP", GAME, false).as_deref(),
            Some("stop")
        );
        assert_eq!(
            canonical_stop_command("/ Stop", GAME, false).as_deref(),
            Some("stop")
        );
        assert_eq!(
            canonical_stop_command("MINECRAFT:Stop", BUKKIT, false).as_deref(),
            Some("minecraft:stop")
        );
        assert_eq!(
            canonical_stop_command("END Back Soon", BUNGEE, true).as_deref(),
            Some("end Back Soon")
        );
        assert_eq!(
            canonical_stop_command("Shutdown", VELOCITY, true).as_deref(),
            Some("shutdown")
        );
        assert_eq!(canonical_stop_command("say STOP", GAME, false), None);
        assert_eq!(canonical_stop_command("minecraft:stop", GAME, false), None);
    }

    #[test]
    fn console_commands_are_sent_without_slashes_or_padding() {
        assert_eq!(normalize_console_command("/ stop"), "stop");
        assert_eq!(normalize_console_command("  //say hi  "), "say hi");
        assert_eq!(normalize_console_command("list"), "list");
        assert_eq!(normalize_console_command("/"), "");
    }
}
