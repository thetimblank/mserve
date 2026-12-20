//! Game rule values read over RCON for the Toybox (`get_gamerules`).
//!
//! Minecraft 1.21.11 renamed the game rules to snake_case, some to a new word
//! (`doDaylightCycle` became `advance_time`). A caller asks for a rule by
//! either name, and each is tried in turn: the naming scheme the first answer
//! used goes first for the rest, so a server usually costs one query per rule.

use super::players::strip_formatting;
use super::rcon::{RconClient, RconSession};
use serde::Serialize;
use std::collections::BTreeMap;

/// `(1.21.11+ name, older name)` of the rules the Toybox reads. A rule missing
/// here is queried only by the name it was asked for.
const RULE_NAMES: &[(&str, &str)] = &[
    ("keep_inventory", "keepInventory"),
    ("mob_griefing", "mobGriefing"),
    ("spawn_mobs", "doMobSpawning"),
    ("advance_time", "doDaylightCycle"),
    ("advance_weather", "doWeatherCycle"),
    ("natural_health_regeneration", "naturalRegeneration"),
    ("show_death_messages", "showDeathMessages"),
    ("immediate_respawn", "doImmediateRespawn"),
    ("spawn_phantoms", "doInsomnia"),
    ("fall_damage", "fallDamage"),
    ("show_advancement_messages", "announceAdvancements"),
    ("players_sleeping_percentage", "playersSleepingPercentage"),
    ("random_tick_speed", "randomTickSpeed"),
    ("respawn_radius", "spawnRadius"),
];

/// More names than any Toybox page asks for: each one is a round trip.
const MAX_RULES_PER_QUERY: usize = 48;

/// A game rule's value: a toggle or a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(in crate::app) enum GameruleValue {
    Bool(bool),
    Int(i64),
}

/// One rule the server answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct GameruleReading {
    /// The name the server understood, for the matching `gamerule` command.
    pub rule: String,
    pub value: GameruleValue,
}

/// True for a name that can only be one game rule (no spaces, no second command).
fn is_valid_rule_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// Parses a `gamerule <rule>` query reply: "Gamerule keepInventory is currently
/// set to: false" (1.13+), "Gamerule minecraft:keep_inventory is currently set
/// to: 3" (1.21.11+) or "keepInventory = false" (older). An error reply (an
/// unknown rule) yields `None`.
pub(in crate::app) fn parse_gamerule_value(response: &str) -> Option<GameruleValue> {
    let text = strip_formatting(response);
    // The syntax error for an unknown rule ends in the rule name, which could
    // be a number.
    if text.contains("<--[HERE]") {
        return None;
    }
    let last = text.split_whitespace().last()?.trim_end_matches('.');
    match last.to_ascii_lowercase().as_str() {
        "true" => Some(GameruleValue::Bool(true)),
        "false" => Some(GameruleValue::Bool(false)),
        _ => last.parse().ok().map(GameruleValue::Int),
    }
}

/// The names to try for `name`, the preferred scheme first, and whether each
/// is the 1.21.11+ one (`None` when the rule has only one name).
fn candidates(name: &str, prefer_new: bool) -> Vec<(String, Option<bool>)> {
    match RULE_NAMES
        .iter()
        .find(|(new, old)| *new == name || *old == name)
    {
        Some((new, old)) if prefer_new => vec![
            ((*new).to_string(), Some(true)),
            ((*old).to_string(), Some(false)),
        ],
        Some((new, old)) => vec![
            ((*old).to_string(), Some(false)),
            ((*new).to_string(), Some(true)),
        ],
        None => vec![(name.to_string(), None)],
    }
}

/// Reads each rule on one connection. An `Err` means the connection broke
/// (an unknown rule still replies), for the session to retry.
fn query_rules(
    client: &mut RconClient,
    names: &[String],
) -> Result<BTreeMap<String, GameruleReading>, String> {
    let mut prefer_new = false;
    let mut readings = BTreeMap::new();
    for name in names {
        if readings.contains_key(name) {
            continue;
        }
        for (rule, is_new) in candidates(name, prefer_new) {
            let Some(value) = parse_gamerule_value(&client.command(&format!("gamerule {rule}"))?)
            else {
                continue;
            };
            if let Some(is_new) = is_new {
                prefer_new = is_new;
            }
            readings.insert(name.clone(), GameruleReading { rule, value });
            break;
        }
    }
    Ok(readings)
}

/// The value of each rule in `names` (either spelling), keyed by the name as
/// asked. A rule this server doesn't have is left out.
pub(in crate::app) fn query_gamerules(
    session: &RconSession,
    names: &[String],
) -> Result<BTreeMap<String, GameruleReading>, String> {
    if names.len() > MAX_RULES_PER_QUERY {
        return Err("Too many game rules asked for at once.".to_string());
    }
    if let Some(name) = names.iter().find(|name| !is_valid_rule_name(name)) {
        return Err(format!("\"{name}\" is not a game rule name."));
    }
    if names.is_empty() {
        return Ok(BTreeMap::new());
    }
    session.query(|client| query_rules(client, names))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::RconConfig;
    use crate::app::support::testkit::{FakeMinecraftServer, FakeServerConfig};

    fn session_for(server: &FakeMinecraftServer) -> RconSession {
        RconSession::new(
            server.host.clone(),
            RconConfig {
                port: server.rcon_port.unwrap(),
                password: "secret".to_string(),
            },
        )
    }

    fn server_with(replies: &[(&str, &str)]) -> FakeMinecraftServer {
        FakeMinecraftServer::start(FakeServerConfig {
            commands: replies
                .iter()
                .map(|(command, reply)| (command.to_string(), reply.to_string()))
                .collect(),
            ..FakeServerConfig::default()
        })
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    fn reading(rule: &str, value: GameruleValue) -> GameruleReading {
        GameruleReading {
            rule: rule.to_string(),
            value,
        }
    }

    #[test]
    fn parses_gamerule_replies() {
        use GameruleValue::{Bool, Int};
        assert_eq!(
            parse_gamerule_value("Gamerule keepInventory is currently set to: false"),
            Some(Bool(false))
        );
        assert_eq!(
            parse_gamerule_value("Gamerule minecraft:random_tick_speed is currently set to: 3"),
            Some(Int(3))
        );
        assert_eq!(
            parse_gamerule_value("keepInventory = true"),
            Some(Bool(true))
        );
        assert_eq!(parse_gamerule_value("§espawnRadius = §f-1"), Some(Int(-1)));
        assert_eq!(
            parse_gamerule_value(
                "Incorrect argument for command\n...gamerule keepInventory<--[HERE]"
            ),
            None
        );
        assert_eq!(
            parse_gamerule_value("Incorrect argument for command\n...gamerule 5<--[HERE]"),
            None
        );
        assert_eq!(
            parse_gamerule_value("No game rule called 'pvp' is available"),
            None
        );
        assert_eq!(parse_gamerule_value(""), None);
    }

    #[test]
    fn reads_older_names_and_sticks_with_them() {
        let server = server_with(&[
            (
                "gamerule keepInventory",
                "Gamerule keepInventory is currently set to: true",
            ),
            (
                "gamerule doDaylightCycle",
                "Gamerule doDaylightCycle is currently set to: false",
            ),
            (
                "gamerule playersSleepingPercentage",
                "Gamerule playersSleepingPercentage is currently set to: 50",
            ),
        ]);
        let result = query_gamerules(
            &session_for(&server),
            &names(&[
                "keep_inventory",
                "advance_time",
                "playersSleepingPercentage",
            ]),
        )
        .unwrap();

        assert_eq!(
            result,
            BTreeMap::from([
                (
                    "keep_inventory".to_string(),
                    reading("keepInventory", GameruleValue::Bool(true))
                ),
                (
                    "advance_time".to_string(),
                    reading("doDaylightCycle", GameruleValue::Bool(false))
                ),
                (
                    "playersSleepingPercentage".to_string(),
                    reading("playersSleepingPercentage", GameruleValue::Int(50))
                ),
            ])
        );
        assert_eq!(
            *server.rcon_commands.lock().unwrap(),
            [
                "gamerule keepInventory",
                "gamerule doDaylightCycle",
                "gamerule playersSleepingPercentage"
            ]
        );
    }

    #[test]
    fn switches_to_the_new_names_once_the_server_answers_one() {
        let server = server_with(&[
            (
                "gamerule keep_inventory",
                "Gamerule minecraft:keep_inventory is currently set to: false",
            ),
            (
                "gamerule advance_weather",
                "Gamerule minecraft:advance_weather is currently set to: true",
            ),
        ]);
        let result = query_gamerules(
            &session_for(&server),
            &names(&["keepInventory", "advance_weather", "doFireTick"]),
        )
        .unwrap();

        assert_eq!(
            result,
            BTreeMap::from([
                (
                    "keepInventory".to_string(),
                    reading("keep_inventory", GameruleValue::Bool(false))
                ),
                (
                    "advance_weather".to_string(),
                    reading("advance_weather", GameruleValue::Bool(true))
                ),
            ])
        );
        // After `keep_inventory` answered, `advance_weather` goes first. A rule
        // with one name (`doFireTick`) is asked once and left out when unknown.
        assert_eq!(
            *server.rcon_commands.lock().unwrap(),
            [
                "gamerule keepInventory",
                "gamerule keep_inventory",
                "gamerule advance_weather",
                "gamerule doFireTick"
            ]
        );
        let json = serde_json::to_value(&result).unwrap();
        assert_eq!(
            json["keepInventory"],
            serde_json::json!({ "rule": "keep_inventory", "value": false })
        );
    }

    #[test]
    fn refuses_names_that_could_smuggle_a_command() {
        let server = server_with(&[]);
        let session = session_for(&server);
        for name in [
            "",
            "keepInventory true",
            "a\nstop",
            "minecraft:keep_inventory",
        ] {
            assert!(
                query_gamerules(&session, &names(&[name])).is_err(),
                "{name}"
            );
        }
        let too_many = vec!["keepInventory".to_string(); MAX_RULES_PER_QUERY + 1];
        assert!(query_gamerules(&session, &too_many).is_err());
        assert!(server.rcon_commands.lock().unwrap().is_empty());
    }
}
