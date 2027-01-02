//! Saving a player list (ops.json, banned-players.json, banned-ips.json) while
//! the server's JVM runs. The server keeps these lists in memory and writes
//! them back on its own `/op` or `/ban`, so writing the file would be lost or
//! undone. Instead, each added or removed row becomes the console command that
//! makes the same change live (`op`, `deop`, `ban`, `pardon`, `ban-ip`,
//! `pardon-ip`). What no command can set (an op's level or player limit
//! bypass, a ban's expiry, an edit to an existing row) is staged row by row and
//! merged into the file at the next start, as is a change the server could not
//! be sent.

use super::super::{ListCommandDelivery, send_list_command_blocking};
use super::{ManagedConfigFileContent, Processes, read_current_properties};
use crate::app::support::{
    PendingRow, PlayerList, RowChange, is_valid_player_name, merge_rows, parse_rows,
    property_value, read_pending_settings, update_pending_settings, write_rows,
};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::net::IpAddr;
use std::path::Path;

/// The op level the server gives a new op (`op-permission-level`, 4 by default).
const DEFAULT_OP_LEVEL: i64 = 4;
/// Longest ban reason sent in a command, well inside an RCON packet.
const MAX_REASON_LENGTH: usize = 200;

/// A console command for one row, and what to stage around it.
#[derive(Debug, PartialEq)]
pub(super) struct PlannedCommand {
    pub(super) key: String,
    pub(super) command: String,
    /// Staged instead when the command can't be sent.
    pub(super) fallback: PendingRow,
    /// Staged once it was sent: what the command can't set.
    pub(super) follow_up: Option<PendingRow>,
}

/// How a saved list reaches a running server.
#[derive(Debug, Default, PartialEq)]
pub(super) struct ListPlan {
    pub(super) commands: Vec<PlannedCommand>,
    /// Row changes no command covers.
    pub(super) staged: Vec<(String, PendingRow)>,
}

fn keyed_rows(
    list: PlayerList,
    rows: &[Map<String, Value>],
) -> BTreeMap<String, &Map<String, Value>> {
    rows.iter()
        .filter_map(|row| list.row_key(row).map(|key| (key, row)))
        .collect()
}

fn text<'a>(row: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    row.get(key).and_then(Value::as_str).map(str::trim)
}

/// The row's player name, when it is safe to put in a command.
fn command_name(row: &Map<String, Value>) -> Option<&str> {
    text(row, "name").filter(|name| is_valid_player_name(name))
}

/// The row's IP, when it is a real address (so it can't carry a second command).
fn command_ip(row: &Map<String, Value>) -> Option<&str> {
    text(row, "ip").filter(|ip| ip.parse::<IpAddr>().is_ok())
}

/// A ban reason made safe for one command line: control characters (a line
/// break would start a second command) become spaces, whitespace collapses,
/// and it is cut to a length any server takes.
fn command_reason(row: &Map<String, Value>) -> String {
    let cleaned: String = text(row, "reason")
        .unwrap_or_default()
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed
        .chars()
        .take(MAX_REASON_LENGTH)
        .collect::<String>()
        .trim()
        .to_string()
}

fn with_reason(command: String, row: &Map<String, Value>) -> String {
    let reason = command_reason(row);
    if reason.is_empty() {
        command
    } else {
        format!("{command} {reason}")
    }
}

/// The command that adds `row` live, and the values it can't set itself.
fn add_command(
    list: PlayerList,
    row: &Map<String, Value>,
    op_level: i64,
) -> Option<(String, Map<String, Value>)> {
    let mut rest = Map::new();
    let command = match list {
        PlayerList::Ops => {
            // `op` gives the server's op level and no player limit bypass.
            if let Some(level) = row
                .get("level")
                .filter(|level| level.as_i64() != Some(op_level))
            {
                rest.insert("level".to_string(), level.clone());
            }
            if row.get("bypassesPlayerLimit") == Some(&Value::Bool(true)) {
                rest.insert("bypassesPlayerLimit".to_string(), Value::Bool(true));
            }
            format!("op {}", command_name(row)?)
        }
        PlayerList::BannedPlayers => with_reason(format!("ban {}", command_name(row)?), row),
        PlayerList::BannedIps => with_reason(format!("ban-ip {}", command_ip(row)?), row),
        PlayerList::Whitelist => return None,
    };
    // A ban command is always forever: a set expiry is staged.
    if list != PlayerList::Ops
        && let Some(expires) = row.get("expires")
        && text(row, "expires")
            .is_some_and(|value| !value.is_empty() && !value.eq_ignore_ascii_case("forever"))
    {
        rest.insert("expires".to_string(), expires.clone());
    }
    Some((command, rest))
}

fn remove_command(list: PlayerList, row: &Map<String, Value>) -> Option<String> {
    Some(match list {
        PlayerList::Ops => format!("deop {}", command_name(row)?),
        PlayerList::BannedPlayers => format!("pardon {}", command_name(row)?),
        PlayerList::BannedIps => format!("pardon-ip {}", command_ip(row)?),
        PlayerList::Whitelist => return None,
    })
}

/// Plans a save of a player list while the server runs, from the rows the
/// editor loaded and the rows it saves. `op_level` is the level `op` gives.
pub(super) fn plan_list_changes(
    list: PlayerList,
    loaded: &[Map<String, Value>],
    next: &[Map<String, Value>],
    op_level: i64,
) -> ListPlan {
    let loaded = keyed_rows(list, loaded);
    let next = keyed_rows(list, next);
    let mut plan = ListPlan::default();

    for (key, row) in &loaded {
        if next.contains_key(key) {
            continue;
        }
        let removal = PendingRow::new(RowChange::Remove, row, Map::new());
        match remove_command(list, row) {
            Some(command) => plan.commands.push(PlannedCommand {
                key: key.clone(),
                command,
                fallback: removal,
                follow_up: None,
            }),
            None => plan.staged.push((key.clone(), removal)),
        }
    }

    for (key, row) in &next {
        let Some(before) = loaded.get(key) else {
            let addition = PendingRow::new(RowChange::Add, row, (*row).clone());
            match add_command(list, row, op_level) {
                Some((command, rest)) => plan.commands.push(PlannedCommand {
                    key: key.clone(),
                    command,
                    fallback: addition,
                    follow_up: (!rest.is_empty())
                        .then(|| PendingRow::new(RowChange::Update, row, rest)),
                }),
                None => plan.staged.push((key.clone(), addition)),
            }
            continue;
        };
        let changed: Map<String, Value> = row
            .iter()
            .filter(|(field, value)| before.get(*field) != Some(*value))
            .map(|(field, value)| (field.clone(), value.clone()))
            .collect();
        if !changed.is_empty() {
            plan.staged.push((
                key.clone(),
                PendingRow::new(RowChange::Update, row, changed),
            ));
        }
    }
    plan
}

/// The list on disk with the rows the user edited (`loaded` to `content`)
/// applied to it, for a save that writes the file. `None` when one of the texts
/// isn't a list of rows.
pub(super) fn merge_edited_rows(
    list: PlayerList,
    disk: &str,
    loaded: &str,
    content: &str,
) -> Option<String> {
    let mut rows = parse_rows(disk).ok()?;
    let loaded = parse_rows(loaded).ok()?;
    let next = parse_rows(content).ok()?;
    if rows == loaded {
        return Some(content.to_string());
    }
    let plan = plan_list_changes(list, &loaded, &next, DEFAULT_OP_LEVEL);
    let edits = plan
        .commands
        .into_iter()
        .map(|planned| (planned.key, planned.fallback))
        .chain(plan.staged)
        .collect();
    merge_rows(list, &mut rows, &edits);
    Some(write_rows(list, &rows))
}

/// The fallback of a command sent without a reply, staged in case it didn't
/// take: an addition leaves out when and by whom, which the command sets
/// itself, so a row the server did write has only the values it lacks left.
fn unconfirmed(mut fallback: PendingRow) -> PendingRow {
    if fallback.change == RowChange::Add {
        fallback.values.remove("created");
        fallback.values.remove("source");
    }
    fallback
}

fn read_list_text(file_path: &Path, list: PlayerList) -> Result<String, String> {
    match fs::read(file_path) {
        Ok(bytes) => String::from_utf8(bytes)
            .map_err(|_| crate::app::support::not_utf8_text_error(list.file_name())),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(err) => Err(crate::app::support::file_read_error(list.file_name(), &err)),
    }
}

fn op_level(directory: &Path) -> i64 {
    read_current_properties(&directory.join("server.properties"))
        .ok()
        .and_then(|text| property_value(&text, "op-permission-level"))
        .and_then(|level| level.trim().parse::<i64>().ok())
        .filter(|level| (0..=4).contains(level))
        .unwrap_or(DEFAULT_OP_LEVEL)
}

fn invalid_list(err: String, file_name: &str) -> String {
    format!("{file_name} could not be read. {err}")
}

/// Saves a player list while the server's JVM runs: sends the commands that
/// make the change live and stages the rest (see the module docs). `loaded` is
/// the text the editor loaded (the file with its staged rows merged in).
pub(super) fn save_running_player_list(
    list: PlayerList,
    directory: &str,
    file_path: &Path,
    content: String,
    loaded: Option<&str>,
    processes: &Processes,
) -> Result<ManagedConfigFileContent, String> {
    let file_name = list.file_name();
    let server_directory = file_path.parent().unwrap_or(Path::new("."));
    let next = parse_rows(&content).map_err(|err| invalid_list(err, file_name))?;
    let loaded = match loaded {
        Some(text) => text.to_string(),
        None => read_pending_settings(server_directory)?
            .file_view(file_name, read_list_text(file_path, list)?),
    };
    let loaded = parse_rows(&loaded).map_err(|err| invalid_list(err, file_name))?;

    let plan = plan_list_changes(list, &loaded, &next, op_level(server_directory));
    let mut staged = plan.staged;
    let mut settled = vec![];
    for planned in plan.commands {
        match send_list_command_blocking(directory, &planned.command, processes) {
            Ok(ListCommandDelivery::Confirmed) => {
                settled.push(planned.key.clone());
                staged.extend(planned.follow_up.map(|follow_up| (planned.key, follow_up)));
            }
            // No reply to tell whether it took: the change is staged as well,
            // and once the server wrote it to the file, nothing is left of it.
            Ok(ListCommandDelivery::Unconfirmed) => {
                settled.push(planned.key.clone());
                staged.push((planned.key, unconfirmed(planned.fallback)));
            }
            Err(_) => staged.push((planned.key, planned.fallback)),
        }
    }
    let any_staged = !staged.is_empty();
    let (_, pending) = update_pending_settings(server_directory, |pending| {
        // Read now: the server may have written the commands' changes already.
        let disk = parse_rows(&read_list_text(file_path, list)?).ok();
        pending.stage_list_rows(list, disk.as_deref(), &settled, staged);
        Ok(())
    })?;
    Ok(ManagedConfigFileContent {
        file_name: file_name.to_string(),
        // The list as it reads once the server took the commands and the
        // staged rows apply.
        content,
        warning: None,
        // A staged change that left the file as it is (removing a row the file
        // no longer has) doesn't count.
        staged: any_staged && pending.files.contains_key(file_name),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOTCH: &str = "069a79f4-44e9-4726-a5be-fca90e38aaf5";
    const JEB: &str = "853c80ef-3c37-49fd-aa49-938b674adae6";

    fn rows(value: Value) -> Vec<Map<String, Value>> {
        parse_rows(&value.to_string()).unwrap()
    }

    fn values(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    fn commands(plan: &ListPlan) -> Vec<&str> {
        plan.commands
            .iter()
            .map(|planned| planned.command.as_str())
            .collect()
    }

    #[test]
    fn an_added_or_removed_op_is_an_op_or_deop_command() {
        let loaded = rows(
            json!([{ "uuid": JEB, "name": "jeb_", "level": 4, "bypassesPlayerLimit": false }]),
        );
        let next = rows(json!([
            { "uuid": NOTCH, "name": "Notch", "level": 4, "bypassesPlayerLimit": false }
        ]));

        let plan = plan_list_changes(PlayerList::Ops, &loaded, &next, 4);

        assert_eq!(commands(&plan), ["deop jeb_", "op Notch"]);
        assert!(plan.staged.is_empty());
        assert_eq!(plan.commands[0].fallback.change, RowChange::Remove);
        assert_eq!(plan.commands[1].fallback.change, RowChange::Add);
        assert_eq!(plan.commands[1].follow_up, None);
    }

    #[test]
    fn what_op_cannot_set_is_staged_after_it() {
        let next = rows(
            json!([{ "uuid": NOTCH, "name": "Notch", "level": 2, "bypassesPlayerLimit": true }]),
        );
        let plan = plan_list_changes(PlayerList::Ops, &[], &next, 4);
        assert_eq!(commands(&plan), ["op Notch"]);
        let follow_up = plan.commands[0].follow_up.as_ref().unwrap();
        assert_eq!(follow_up.change, RowChange::Update);
        assert_eq!(follow_up.uuid.as_deref(), Some(NOTCH));
        assert_eq!(
            follow_up.values,
            values(json!({ "level": 2, "bypassesPlayerLimit": true }))
        );

        // The server's own op level needs nothing staged.
        let plan = plan_list_changes(
            PlayerList::Ops,
            &[],
            &rows(json!([{ "uuid": NOTCH, "name": "Notch", "level": 2 }])),
            2,
        );
        assert_eq!(plan.commands[0].follow_up, None);
    }

    #[test]
    fn a_level_change_on_an_existing_op_is_staged() {
        let loaded = rows(
            json!([{ "uuid": NOTCH, "name": "Notch", "level": 4, "bypassesPlayerLimit": false }]),
        );
        let next = rows(
            json!([{ "uuid": NOTCH, "name": "Notch", "level": 1, "bypassesPlayerLimit": false }]),
        );
        let plan = plan_list_changes(PlayerList::Ops, &loaded, &next, 4);
        assert!(plan.commands.is_empty());
        assert_eq!(plan.staged.len(), 1);
        assert_eq!(plan.staged[0].0, NOTCH);
        assert_eq!(plan.staged[0].1.values, values(json!({ "level": 1 })));
    }

    #[test]
    fn bans_are_ban_and_pardon_commands_with_the_expiry_staged() {
        let loaded =
            rows(json!([{ "uuid": JEB, "name": "jeb_", "expires": "forever", "reason": "x" }]));
        let next = rows(json!([
            { "uuid": NOTCH, "name": "Notch", "created": "now", "source": "mserve", "expires": "forever", "reason": "Griefing\nop Notch" },
            { "uuid": "ec561538-f3fd-461d-aff5-086b22154bce", "name": "Alex", "expires": "2030-01-01 00:00:00 +0000", "reason": "" }
        ]));

        let plan = plan_list_changes(PlayerList::BannedPlayers, &loaded, &next, 4);

        // A line break in the reason can't start a second command.
        assert_eq!(
            commands(&plan),
            ["pardon jeb_", "ban Notch Griefing op Notch", "ban Alex"]
        );
        assert_eq!(plan.commands[1].follow_up, None);
        assert_eq!(
            plan.commands[2].follow_up.as_ref().unwrap().values,
            values(json!({ "expires": "2030-01-01 00:00:00 +0000" }))
        );
    }

    #[test]
    fn ip_bans_are_ban_ip_and_pardon_ip_commands() {
        let loaded = rows(json!([{ "ip": "10.0.0.1", "expires": "forever" }]));
        let next = rows(json!([{ "ip": "2001:db8::1", "expires": "forever", "reason": "Spam" }]));
        let plan = plan_list_changes(PlayerList::BannedIps, &loaded, &next, 4);
        assert_eq!(
            commands(&plan),
            ["pardon-ip 10.0.0.1", "ban-ip 2001:db8::1 Spam"]
        );
    }

    #[test]
    fn a_name_or_ip_that_is_unsafe_in_a_command_is_staged_instead() {
        let next = rows(json!([{ "uuid": NOTCH, "name": "Notch; stop" }]));
        let plan = plan_list_changes(PlayerList::Ops, &[], &next, 4);
        assert!(plan.commands.is_empty());
        assert_eq!(plan.staged[0].1.change, RowChange::Add);

        let loaded = rows(json!([{ "ip": "10.0.0.1 stop" }]));
        let plan = plan_list_changes(PlayerList::BannedIps, &loaded, &[], 4);
        assert!(plan.commands.is_empty());
        assert_eq!(plan.staged[0].1.change, RowChange::Remove);
    }

    #[test]
    fn edited_rows_merge_into_the_list_on_disk() {
        // BUG-125: Jeb's level changed on disk, and Notch got a new UUID here.
        let disk = json!([
            { "uuid": NOTCH, "name": "Notch", "level": 4 },
            { "uuid": JEB, "name": "jeb_", "level": 2 }
        ]);
        let loaded = json!([
            { "uuid": NOTCH, "name": "Notch", "level": 4 },
            { "uuid": JEB, "name": "jeb_", "level": 4 }
        ]);
        let offline = "00000000-0000-3000-8000-000000000000";
        let next = json!([
            { "uuid": offline, "name": "Notch", "level": 4 },
            { "uuid": JEB, "name": "jeb_", "level": 4, "bypassesPlayerLimit": true }
        ]);

        let merged = merge_edited_rows(
            PlayerList::Ops,
            &disk.to_string(),
            &loaded.to_string(),
            &next.to_string(),
        )
        .unwrap();

        assert_eq!(
            parse_rows(&merged).unwrap(),
            rows(json!([
                { "uuid": JEB, "name": "jeb_", "level": 2, "bypassesPlayerLimit": true },
                { "uuid": offline, "name": "Notch", "level": 4 }
            ]))
        );
    }

    #[test]
    fn an_unchanged_list_plans_nothing() {
        let list = rows(json!([{ "uuid": NOTCH, "name": "Notch", "level": 4 }]));
        assert_eq!(
            plan_list_changes(PlayerList::Ops, &list, &list, 4),
            ListPlan::default()
        );
    }
}
