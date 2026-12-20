//! The Toybox data the scheduler runs, in `.mserve-toybox.json`:
//!
//! - `announcements`: a message sent every N minutes, optionally only while
//!   players are online.
//! - `timers`: saved countdowns (name, length, how they show, an end action),
//!   started from the Toybox or by a schedule.
//! - `schedules`: an action at a time of day or every N minutes, optionally
//!   only while players are online.
//! - `custom_buttons`: the user's own buttons (`custom_buttons.rs`), which a
//!   schedule can run too.
//!
//! Every entry has a stable `id`. The actions a schedule (or a timer's end)
//! runs are one tagged type, [`ToyboxScheduledAction`] (`{"type": "backup"}`,
//! `{"type": "restart", "warning_minutes": 5}`…), so a later unit adds a
//! `type` without a schema bump. Each entry is read on its own: one this
//! build can't read (a newer mserve's action type, a hand edit gone wrong) is
//! left out of the view, never run, and kept as it is on the next save.
//!
//! On disk the keys are `snake_case` like the rest of the sidecar; over IPC
//! they are camelCase. One set of types serves both: the disk form is the IPC
//! form with its object keys renamed ([`keys_to_snake_case`]).

use super::custom_buttons::{ToyboxCustomButton, check_custom_button};
use super::{ReadError, ToyboxFile, edit_toybox_file, read_file};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// The most entries one list keeps.
const MAX_ENTRIES: usize = 50;
const MAX_ID_LEN: usize = 64;
/// The longest message: the chat limit, like Broadcast.
pub(in crate::app) const MAX_MESSAGE_LEN: usize = 256;
const MAX_TIMER_NAME_LEN: usize = 64;
/// The longest custom command (the console takes longer lines, chat 256).
pub(in crate::app) const MAX_COMMAND_LEN: usize = 1000;
/// A week: the longest repeat.
const MAX_EVERY_MINUTES: u32 = 7 * 24 * 60;
const MIN_TIMER_SECONDS: u32 = 5;
/// A day: the longest countdown.
const MAX_TIMER_SECONDS: u32 = 24 * 60 * 60;
/// The longest player warning before a scheduled restart.
const MAX_WARNING_MINUTES: u32 = 60;

/// The named chat colors of Minecraft's text components.
pub(in crate::app) const TEXT_COLORS: [&str; 16] = [
    "white",
    "yellow",
    "gold",
    "green",
    "dark_green",
    "aqua",
    "dark_aqua",
    "blue",
    "dark_blue",
    "light_purple",
    "dark_purple",
    "red",
    "dark_red",
    "gray",
    "dark_gray",
    "black",
];

/// The events a random fun event can pick (`toybox_scheduler/fun.rs` builds them).
pub(in crate::app) const FUN_EVENTS: [&str; 5] = [
    "fireworks",
    "lightning-storm",
    "mob-drop",
    "launch",
    "random-teleport",
];

pub(super) fn default_color() -> String {
    "white".to_string()
}

fn default_true() -> bool {
    true
}

/// Where a message shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(in crate::app) enum ToyboxMessageDisplay {
    /// A chat line (`tellraw`).
    #[default]
    Chat,
    /// A title across the screen (1.8+, else chat).
    Title,
    /// The line above the hotbar (1.11+, else chat).
    Actionbar,
}

/// A message to everyone online.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct ToyboxMessage {
    /// As typed. A blank message sends nothing.
    pub text: String,
    /// One of [`TEXT_COLORS`].
    #[serde(default = "default_color")]
    pub color: String,
    #[serde(default)]
    pub display: ToyboxMessageDisplay,
}

/// What a schedule runs, or what happens when a countdown ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub(in crate::app) enum ToyboxScheduledAction {
    Message {
        message: ToyboxMessage,
    },
    /// A graceful restart through the normal restart path. A warning of N
    /// minutes counts down in chat first (a countdown's own end ignores it:
    /// the countdown was the warning).
    #[serde(rename_all = "camelCase")]
    Restart {
        #[serde(default)]
        warning_minutes: u32,
    },
    /// A backup through the automatic backup path (reason `scheduled`).
    Backup,
    /// One console command, sent like the console sends it.
    Command {
        command: String,
    },
    /// Starts a saved countdown timer (schedules only).
    #[serde(rename_all = "camelCase")]
    StartTimer {
        timer_id: String,
    },
    /// One of `events` ([`FUN_EVENTS`]), picked at random each time.
    RandomFunEvent {
        events: Vec<String>,
    },
    /// Runs a custom button that needs no picked player.
    #[serde(rename_all = "camelCase")]
    CustomButton {
        button_id: String,
    },
}

/// A message sent every N minutes while the server is online.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct ToyboxAnnouncement {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub message: ToyboxMessage,
    pub every_minutes: u32,
    /// Skips a turn that falls while the server is known to be empty.
    #[serde(default)]
    pub only_when_players_online: bool,
}

/// How a countdown shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(in crate::app) enum ToyboxTimerDisplay {
    /// A boss bar that empties (1.13+, else the action bar).
    #[default]
    Bossbar,
    /// The time left above the hotbar, every second (1.11+, else chat).
    Actionbar,
    /// A chat line at milestones (10, 5, 1 minutes, 30, 10, 5..1 seconds).
    Chat,
}

/// A saved countdown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct ToyboxTimer {
    pub id: String,
    pub name: String,
    pub seconds: u32,
    #[serde(default)]
    pub display: ToyboxTimerDisplay,
    #[serde(default = "default_color")]
    pub color: String,
    /// What happens at zero. Never `start-timer`.
    pub end: ToyboxScheduledAction,
}

/// When a schedule runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub(in crate::app) enum ToyboxScheduleWhen {
    /// Every day at `time` (`HH:MM`, local time), while the server is online.
    Daily { time: String },
    /// Every N minutes, counted from when the server came online.
    #[serde(rename_all = "camelCase")]
    Interval { every_minutes: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct ToyboxSchedule {
    pub id: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub when: ToyboxScheduleWhen,
    pub action: ToyboxScheduledAction,
    /// Skips a turn that falls while the server is known to be empty (off for
    /// schedules saved before it existed).
    #[serde(default)]
    pub only_when_players_online: bool,
}

/// `get_server_toybox_schedules`: the entries this build can run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct ServerToyboxSchedules {
    pub announcements: Vec<ToyboxAnnouncement>,
    pub timers: Vec<ToyboxTimer>,
    pub schedules: Vec<ToyboxSchedule>,
    pub custom_buttons: Vec<ToyboxCustomButton>,
    /// Entries this build can't read (a newer mserve's), kept on every save.
    pub unsupported: usize,
}

/// `set_server_toybox_schedules`: each list that is set replaces the stored
/// one (entries this build can't read are kept); the others are left alone.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct ServerToyboxSchedulesPatch {
    #[serde(default)]
    pub announcements: Option<Vec<ToyboxAnnouncement>>,
    #[serde(default)]
    pub timers: Option<Vec<ToyboxTimer>>,
    #[serde(default)]
    pub schedules: Option<Vec<ToyboxSchedule>>,
    #[serde(default)]
    pub custom_buttons: Option<Vec<ToyboxCustomButton>>,
}

// ---- Key case ----

fn snake_to_camel(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    let mut upper = false;
    for c in key.chars() {
        if c == '_' {
            upper = true;
        } else if upper {
            out.push(c.to_ascii_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

fn camel_to_snake(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    for c in key.chars() {
        if c.is_ascii_uppercase() {
            out.push('_');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// Renames every object key (never a value: message text is a value).
fn rename_keys(value: Value, rename: &impl Fn(&str) -> String) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, value)| (rename(&key), rename_keys(value, rename)))
                .collect::<Map<_, _>>(),
        ),
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| rename_keys(item, rename))
                .collect(),
        ),
        other => other,
    }
}

pub(in crate::app) fn keys_to_snake_case(value: Value) -> Value {
    rename_keys(value, &camel_to_snake)
}

fn keys_to_camel_case(value: Value) -> Value {
    rename_keys(value, &snake_to_camel)
}

// ---- Validation ----

pub(super) fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_LEN
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn check_id(id: &str, seen: &mut HashSet<String>) -> Result<(), String> {
    if !is_valid_id(id) {
        return Err(format!("\"{id}\" is not a valid Toybox id."));
    }
    if !seen.insert(id.to_string()) {
        return Err(format!("Two Toybox entries share the id \"{id}\"."));
    }
    Ok(())
}

fn check_range(value: u32, min: u32, max: u32, what: &str) -> Result<(), String> {
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(format!("{what} must be from {min} to {max}."))
    }
}

fn check_message(message: &ToyboxMessage) -> Result<(), String> {
    if message.text.chars().count() > MAX_MESSAGE_LEN {
        return Err(format!(
            "A message can be at most {MAX_MESSAGE_LEN} characters."
        ));
    }
    if !TEXT_COLORS.contains(&message.color.as_str()) {
        return Err(format!("\"{}\" is not a text color.", message.color));
    }
    Ok(())
}

/// `HH:MM`, 00:00 to 23:59: the hour and minute.
pub(in crate::app) fn parse_time_of_day(time: &str) -> Option<(u32, u32)> {
    let (hours, minutes) = time.split_once(':')?;
    if hours.len() != 2 || minutes.len() != 2 {
        return None;
    }
    let hours: u32 = hours.parse().ok()?;
    let minutes: u32 = minutes.parse().ok()?;
    (hours < 24 && minutes < 60).then_some((hours, minutes))
}

pub(super) fn check_command_len(command: &str) -> Result<(), String> {
    if command.chars().count() > MAX_COMMAND_LEN {
        Err(format!(
            "A command can be at most {MAX_COMMAND_LEN} characters."
        ))
    } else {
        Ok(())
    }
}

fn check_action(action: &ToyboxScheduledAction, in_timer: bool) -> Result<(), String> {
    match action {
        ToyboxScheduledAction::Message { message } => check_message(message),
        ToyboxScheduledAction::Restart { warning_minutes } => {
            check_range(*warning_minutes, 0, MAX_WARNING_MINUTES, "The warning")
        }
        ToyboxScheduledAction::Backup => Ok(()),
        ToyboxScheduledAction::Command { command } => check_command_len(command),
        ToyboxScheduledAction::StartTimer { timer_id } => {
            if in_timer {
                Err("A timer can't start another timer when it ends.".to_string())
            } else if is_valid_id(timer_id) {
                Ok(())
            } else {
                Err("Pick a timer to start.".to_string())
            }
        }
        ToyboxScheduledAction::RandomFunEvent { events } => {
            if events.is_empty() {
                Err("Pick at least one fun event.".to_string())
            } else if let Some(unknown) = events.iter().find(|e| !FUN_EVENTS.contains(&e.as_str()))
            {
                Err(format!("\"{unknown}\" is not a fun event."))
            } else {
                Ok(())
            }
        }
        ToyboxScheduledAction::CustomButton { button_id } => {
            if is_valid_id(button_id) {
                Ok(())
            } else {
                Err("Pick a custom button to run.".to_string())
            }
        }
    }
}

fn check_announcement(entry: &ToyboxAnnouncement) -> Result<(), String> {
    check_message(&entry.message)?;
    check_range(entry.every_minutes, 1, MAX_EVERY_MINUTES, "The repeat")
}

fn check_timer(entry: &ToyboxTimer) -> Result<(), String> {
    if entry.name.chars().count() > MAX_TIMER_NAME_LEN {
        return Err(format!(
            "A timer name can be at most {MAX_TIMER_NAME_LEN} characters."
        ));
    }
    if !TEXT_COLORS.contains(&entry.color.as_str()) {
        return Err(format!("\"{}\" is not a text color.", entry.color));
    }
    check_range(
        entry.seconds,
        MIN_TIMER_SECONDS,
        MAX_TIMER_SECONDS,
        "A timer's length in seconds",
    )?;
    check_action(&entry.end, true)
}

fn check_schedule(entry: &ToyboxSchedule) -> Result<(), String> {
    match &entry.when {
        ToyboxScheduleWhen::Daily { time } => {
            if parse_time_of_day(time).is_none() {
                return Err(format!("\"{time}\" is not a time of day (HH:MM)."));
            }
        }
        ToyboxScheduleWhen::Interval { every_minutes } => {
            check_range(*every_minutes, 1, MAX_EVERY_MINUTES, "The repeat")?;
        }
    }
    check_action(&entry.action, false)
}

/// A countdown started by hand (`start_toybox_timer`) is checked like a saved one.
pub(in crate::app) fn validate_toybox_timer(timer: &ToyboxTimer) -> Result<(), String> {
    check_timer(timer)?;
    check_id(&timer.id, &mut HashSet::new())
}

fn check_list<T>(
    entries: &[T],
    id: impl Fn(&T) -> &str,
    check: impl Fn(&T) -> Result<(), String>,
) -> Result<(), String> {
    if entries.len() > MAX_ENTRIES {
        return Err(format!(
            "A Toybox list keeps at most {MAX_ENTRIES} entries."
        ));
    }
    let mut seen = HashSet::new();
    for entry in entries {
        check_id(id(entry), &mut seen)?;
        check(entry)?;
    }
    Ok(())
}

// ---- Reading and writing ----

/// The entries of a stored list this build can read and check, plus the raw
/// ones it can't (kept on save).
fn parse_list<T: DeserializeOwned>(
    raw: Option<&Vec<Value>>,
    check: impl Fn(&T) -> Result<(), String>,
) -> (Vec<T>, Vec<Value>) {
    let mut entries = Vec::new();
    let mut unsupported = Vec::new();
    for value in raw.into_iter().flatten() {
        match serde_json::from_value::<T>(keys_to_camel_case(value.clone())) {
            Ok(entry) if check(&entry).is_ok() => entries.push(entry),
            _ => unsupported.push(value.clone()),
        }
    }
    (entries, unsupported)
}

fn to_schedules_view(file: &ToyboxFile) -> ServerToyboxSchedules {
    let (announcements, a) = parse_list(file.announcements.as_ref(), check_announcement);
    let (timers, t) = parse_list(file.timers.as_ref(), check_timer);
    let (schedules, s) = parse_list(file.schedules.as_ref(), check_schedule);
    let (custom_buttons, b) = parse_list(file.custom_buttons.as_ref(), check_custom_button);
    ServerToyboxSchedules {
        announcements,
        timers,
        schedules,
        custom_buttons,
        unsupported: a.len() + t.len() + s.len() + b.len(),
    }
}

/// The server's announcements, timers and schedules. A missing sidecar, or one
/// that isn't valid JSON, reads as none; one that can't be read is an error.
pub(in crate::app) fn read_server_toybox_schedules(
    directory: &Path,
) -> Result<ServerToyboxSchedules, String> {
    match read_file(directory) {
        Ok(file) => Ok(file.as_ref().map(to_schedules_view).unwrap_or_default()),
        Err(ReadError::Corrupt) => Ok(ServerToyboxSchedules::default()),
        Err(ReadError::Io(err)) => Err(format!("Could not read {}. {err}", super::TOYBOX_FILE)),
    }
}

/// `typed` laid over `raw`: keys `raw` has that `typed` doesn't (a newer
/// mserve's fields) are kept, at every level. An object whose `type` changed
/// (another action) is replaced whole, so no field of the old kind lingers.
fn overlay(raw: Value, typed: Value) -> Value {
    match (raw, typed) {
        (Value::Object(mut raw), Value::Object(typed)) if raw.get("type") == typed.get("type") => {
            for (key, value) in typed {
                let merged = match raw.remove(&key) {
                    Some(old) => overlay(old, value),
                    None => value,
                };
                raw.insert(key, merged);
            }
            Value::Object(raw)
        }
        (_, typed) => typed,
    }
}

/// `entries` in the disk form, each laid over the stored entry with its id
/// (so fields a newer mserve added survive), followed by the stored entries
/// this build can't read.
fn merge_list<T: Serialize + DeserializeOwned>(
    entries: &[T],
    stored: Option<&Vec<Value>>,
    check: impl Fn(&T) -> Result<(), String>,
) -> Result<Vec<Value>, String> {
    let id_of = |value: &Value| value.get("id").and_then(Value::as_str).map(str::to_string);
    let mut by_id: HashMap<String, Value> = stored
        .into_iter()
        .flatten()
        .filter_map(|value| Some((id_of(value)?, value.clone())))
        .collect();
    let mut merged = Vec::with_capacity(entries.len());
    let mut ids = HashSet::new();
    for entry in entries {
        let typed = serde_json::to_value(entry)
            .map(keys_to_snake_case)
            .map_err(|err| err.to_string())?;
        let id = id_of(&typed).unwrap_or_default();
        ids.insert(id.clone());
        merged.push(match by_id.remove(&id) {
            Some(raw) => overlay(raw, typed),
            None => typed,
        });
    }
    let (_, unsupported) = parse_list::<T>(stored, check);
    merged.extend(
        unsupported
            .into_iter()
            .filter(|value| id_of(value).is_none_or(|id| !ids.contains(&id))),
    );
    Ok(merged)
}

/// Saves the lists `patch` sets (each checked first: nothing is written when
/// one entry is invalid) and returns what is stored now.
pub(in crate::app) fn update_server_toybox_schedules(
    directory: &Path,
    patch: ServerToyboxSchedulesPatch,
) -> Result<ServerToyboxSchedules, String> {
    if let Some(entries) = &patch.announcements {
        check_list(entries, |entry| &entry.id, check_announcement)?;
    }
    if let Some(entries) = &patch.timers {
        check_list(entries, |entry| &entry.id, check_timer)?;
    }
    if let Some(entries) = &patch.schedules {
        check_list(entries, |entry| &entry.id, check_schedule)?;
    }
    if let Some(entries) = &patch.custom_buttons {
        check_list(entries, |entry| &entry.id, check_custom_button)?;
    }

    let mut failure = None;
    let file = edit_toybox_file(directory, |file| {
        let mut apply = || -> Result<(), String> {
            if let Some(entries) = &patch.announcements {
                file.announcements = Some(merge_list(
                    entries,
                    file.announcements.as_ref(),
                    check_announcement,
                )?);
            }
            if let Some(entries) = &patch.timers {
                file.timers = Some(merge_list(entries, file.timers.as_ref(), check_timer)?);
            }
            if let Some(entries) = &patch.schedules {
                file.schedules = Some(merge_list(
                    entries,
                    file.schedules.as_ref(),
                    check_schedule,
                )?);
            }
            if let Some(entries) = &patch.custom_buttons {
                file.custom_buttons = Some(merge_list(
                    entries,
                    file.custom_buttons.as_ref(),
                    check_custom_button,
                )?);
            }
            Ok(())
        };
        failure = apply().err();
    })?;
    match failure {
        Some(err) => Err(err),
        None => Ok(to_schedules_view(&file)),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ServerToyboxPatch, ToyboxButtonTarget, sidecar_path, update_server_toybox};
    use super::*;
    use serde_json::json;
    use std::fs;

    fn stored(directory: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(sidecar_path(directory)).unwrap()).unwrap()
    }

    fn message(text: &str) -> ToyboxMessage {
        ToyboxMessage {
            text: text.to_string(),
            color: "gold".to_string(),
            display: ToyboxMessageDisplay::Chat,
        }
    }

    fn announcement(id: &str) -> ToyboxAnnouncement {
        ToyboxAnnouncement {
            id: id.to_string(),
            enabled: true,
            message: message("Vote for us!"),
            every_minutes: 30,
            only_when_players_online: true,
        }
    }

    fn restart_timer() -> ToyboxTimer {
        ToyboxTimer {
            id: "t1".to_string(),
            name: "Restart".to_string(),
            seconds: 300,
            display: ToyboxTimerDisplay::Bossbar,
            color: "red".to_string(),
            end: ToyboxScheduledAction::Restart { warning_minutes: 0 },
        }
    }

    fn daily_restart() -> ToyboxSchedule {
        ToyboxSchedule {
            id: "s1".to_string(),
            enabled: true,
            when: ToyboxScheduleWhen::Daily {
                time: "04:00".to_string(),
            },
            action: ToyboxScheduledAction::Restart { warning_minutes: 5 },
            only_when_players_online: false,
        }
    }

    fn full_patch() -> ServerToyboxSchedulesPatch {
        ServerToyboxSchedulesPatch {
            announcements: Some(vec![announcement("a1")]),
            timers: Some(vec![restart_timer()]),
            schedules: Some(vec![daily_restart()]),
            custom_buttons: None,
        }
    }

    #[test]
    fn the_lists_round_trip_in_snake_case_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let saved = update_server_toybox_schedules(dir.path(), full_patch()).unwrap();

        assert_eq!(saved.announcements, vec![announcement("a1")]);
        assert_eq!(saved.timers, vec![restart_timer()]);
        assert_eq!(saved.schedules, vec![daily_restart()]);
        assert_eq!(saved.unsupported, 0);
        assert_eq!(read_server_toybox_schedules(dir.path()), Ok(saved));

        let disk = stored(dir.path());
        assert_eq!(
            disk["announcements"][0],
            json!({
                "id": "a1",
                "enabled": true,
                "message": { "text": "Vote for us!", "color": "gold", "display": "chat" },
                "every_minutes": 30,
                "only_when_players_online": true,
            })
        );
        assert_eq!(
            disk["schedules"][0],
            json!({
                "id": "s1",
                "enabled": true,
                "when": { "type": "daily", "time": "04:00" },
                "action": { "type": "restart", "warning_minutes": 5 },
                "only_when_players_online": false,
            })
        );
    }

    #[test]
    fn the_ipc_form_is_camel_case() {
        let view = ServerToyboxSchedules {
            announcements: vec![announcement("a1")],
            schedules: vec![ToyboxSchedule {
                action: ToyboxScheduledAction::StartTimer {
                    timer_id: "t1".to_string(),
                },
                ..daily_restart()
            }],
            ..ServerToyboxSchedules::default()
        };
        let value = serde_json::to_value(&view).unwrap();
        assert_eq!(value["announcements"][0]["everyMinutes"], 30);
        assert_eq!(value["announcements"][0]["onlyWhenPlayersOnline"], true);
        assert_eq!(
            value["schedules"][0]["action"],
            json!({ "type": "start-timer", "timerId": "t1" })
        );
    }

    #[test]
    fn pins_and_schedules_keep_each_other() {
        let dir = tempfile::tempdir().unwrap();
        update_server_toybox(
            dir.path(),
            ServerToyboxPatch {
                pins: Some(vec!["kick".to_string()]),
            },
        )
        .unwrap();
        update_server_toybox_schedules(dir.path(), full_patch()).unwrap();
        update_server_toybox(
            dir.path(),
            ServerToyboxPatch {
                pins: Some(vec!["ban".to_string()]),
            },
        )
        .unwrap();

        let disk = stored(dir.path());
        assert_eq!(disk["pins"], json!(["ban"]));
        assert_eq!(disk["timers"][0]["id"], "t1");
    }

    #[test]
    fn a_patch_replaces_only_the_lists_it_sets() {
        let dir = tempfile::tempdir().unwrap();
        update_server_toybox_schedules(dir.path(), full_patch()).unwrap();
        let saved = update_server_toybox_schedules(
            dir.path(),
            ServerToyboxSchedulesPatch {
                announcements: Some(Vec::new()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(saved.announcements.is_empty());
        assert_eq!(saved.timers.len(), 1);
        assert_eq!(saved.schedules.len(), 1);
    }

    #[test]
    fn an_entry_from_a_newer_mserve_is_left_out_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let future = json!({
            "id": "s9",
            "enabled": true,
            "when": { "type": "interval", "every_minutes": 10 },
            "action": { "type": "play-sound", "sound": "bell" },
        });
        fs::write(
            sidecar_path(dir.path()),
            json!({ "version": 1, "schedules": [future.clone()] }).to_string(),
        )
        .unwrap();

        let view = read_server_toybox_schedules(dir.path()).unwrap();
        assert!(view.schedules.is_empty());
        assert_eq!(view.unsupported, 1);

        update_server_toybox_schedules(
            dir.path(),
            ServerToyboxSchedulesPatch {
                schedules: Some(vec![daily_restart()]),
                ..Default::default()
            },
        )
        .unwrap();
        let disk = stored(dir.path());
        assert_eq!(disk["schedules"][0]["id"], "s1");
        assert_eq!(disk["schedules"][1], future);
    }

    #[test]
    fn fields_a_newer_mserve_added_to_an_entry_survive_an_edit() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            sidecar_path(dir.path()),
            json!({
                "version": 1,
                "announcements": [{
                    "id": "a1",
                    "enabled": true,
                    "message": { "text": "Old", "color": "gold", "display": "chat", "sound": "bell" },
                    "every_minutes": 30,
                    "only_when_players_online": true,
                    "weekdays": ["sat", "sun"],
                }],
                "schedules": [{
                    "id": "s1",
                    "enabled": true,
                    "when": { "type": "daily", "time": "04:00" },
                    "action": { "type": "restart", "warning_minutes": 5, "kick_message": "Brb" },
                }],
            })
            .to_string(),
        )
        .unwrap();
        let view = read_server_toybox_schedules(dir.path()).unwrap();
        assert_eq!(view.unsupported, 0);

        let mut announcement = view.announcements[0].clone();
        announcement.message.text = "New".to_string();
        let mut schedule = view.schedules[0].clone();
        schedule.action = ToyboxScheduledAction::Backup;
        update_server_toybox_schedules(
            dir.path(),
            ServerToyboxSchedulesPatch {
                announcements: Some(vec![announcement]),
                schedules: Some(vec![schedule]),
                ..Default::default()
            },
        )
        .unwrap();

        let disk = stored(dir.path());
        assert_eq!(disk["announcements"][0]["message"]["text"], "New");
        assert_eq!(disk["announcements"][0]["message"]["sound"], "bell");
        assert_eq!(disk["announcements"][0]["weekdays"], json!(["sat", "sun"]));
        // Another kind of action replaces the old one whole.
        assert_eq!(disk["schedules"][0]["action"], json!({ "type": "backup" }));
    }

    #[test]
    fn invalid_entries_are_refused_and_nothing_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let bad_patches = [
            ServerToyboxSchedulesPatch {
                announcements: Some(vec![ToyboxAnnouncement {
                    every_minutes: 0,
                    ..announcement("a1")
                }]),
                ..Default::default()
            },
            ServerToyboxSchedulesPatch {
                announcements: Some(vec![announcement("a1"), announcement("a1")]),
                ..Default::default()
            },
            ServerToyboxSchedulesPatch {
                announcements: Some(vec![ToyboxAnnouncement {
                    message: ToyboxMessage {
                        color: "#ff0000".to_string(),
                        ..message("hi")
                    },
                    ..announcement("a1")
                }]),
                ..Default::default()
            },
            ServerToyboxSchedulesPatch {
                timers: Some(vec![ToyboxTimer {
                    end: ToyboxScheduledAction::StartTimer {
                        timer_id: "t1".to_string(),
                    },
                    ..restart_timer()
                }]),
                ..Default::default()
            },
            ServerToyboxSchedulesPatch {
                timers: Some(vec![ToyboxTimer {
                    seconds: 1,
                    ..restart_timer()
                }]),
                ..Default::default()
            },
            ServerToyboxSchedulesPatch {
                schedules: Some(vec![ToyboxSchedule {
                    when: ToyboxScheduleWhen::Daily {
                        time: "24:00".to_string(),
                    },
                    ..daily_restart()
                }]),
                ..Default::default()
            },
            ServerToyboxSchedulesPatch {
                schedules: Some(vec![ToyboxSchedule {
                    id: "two words".to_string(),
                    ..daily_restart()
                }]),
                ..Default::default()
            },
        ];
        for patch in bad_patches {
            assert!(update_server_toybox_schedules(dir.path(), patch).is_err());
        }
        assert!(!sidecar_path(dir.path()).exists());
    }

    fn button(id: &str) -> ToyboxCustomButton {
        ToyboxCustomButton {
            id: id.to_string(),
            name: "Cake for all".to_string(),
            color: "aqua".to_string(),
            commands: vec!["give {player} cake".to_string(), "say yum".to_string()],
            target: ToyboxButtonTarget::Each,
            confirm: true,
        }
    }

    #[test]
    fn custom_buttons_round_trip_in_snake_case_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let saved = update_server_toybox_schedules(
            dir.path(),
            ServerToyboxSchedulesPatch {
                custom_buttons: Some(vec![button("b1")]),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(saved.custom_buttons, vec![button("b1")]);
        assert_eq!(read_server_toybox_schedules(dir.path()), Ok(saved.clone()));
        assert_eq!(
            stored(dir.path())["custom_buttons"][0],
            json!({
                "id": "b1",
                "name": "Cake for all",
                "color": "aqua",
                "commands": ["give {player} cake", "say yum"],
                "target": "each",
                "confirm": true,
            })
        );
        // Over IPC the list is `customButtons`.
        assert_eq!(
            serde_json::to_value(&saved).unwrap()["customButtons"][0]["target"],
            "each"
        );
    }

    #[test]
    fn a_custom_button_keeps_fields_a_newer_mserve_added_and_unreadable_ones_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let future = json!({ "id": "b9", "name": "Sound", "kind": "sound", "target": "nearby" });
        fs::write(
            sidecar_path(dir.path()),
            json!({
                "version": 1,
                "custom_buttons": [
                    {
                        "id": "b1",
                        "name": "Old",
                        "color": "aqua",
                        "commands": ["time set day"],
                        "target": "none",
                        "confirm": false,
                        "icon": "sun",
                    },
                    future.clone(),
                ],
            })
            .to_string(),
        )
        .unwrap();
        let view = read_server_toybox_schedules(dir.path()).unwrap();
        assert_eq!(view.unsupported, 1);
        assert_eq!(view.custom_buttons.len(), 1);

        let mut edited = view.custom_buttons[0].clone();
        edited.name = "New".to_string();
        update_server_toybox_schedules(
            dir.path(),
            ServerToyboxSchedulesPatch {
                custom_buttons: Some(vec![edited]),
                ..Default::default()
            },
        )
        .unwrap();
        let disk = stored(dir.path());
        assert_eq!(disk["custom_buttons"][0]["name"], "New");
        assert_eq!(disk["custom_buttons"][0]["icon"], "sun");
        assert_eq!(disk["custom_buttons"][1], future);
    }

    #[test]
    fn invalid_custom_buttons_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let bad = [
            ToyboxCustomButton {
                commands: vec!["say hi\nstop".to_string()],
                ..button("b1")
            },
            ToyboxCustomButton {
                commands: vec!["say hi".to_string(); 11],
                ..button("b1")
            },
            ToyboxCustomButton {
                commands: vec!["a".repeat(MAX_COMMAND_LEN + 1)],
                ..button("b1")
            },
            ToyboxCustomButton {
                color: "#00ffff".to_string(),
                ..button("b1")
            },
            // `custom:` + the id must fit a 64 character pin.
            button(&"b".repeat(58)),
            button("two words"),
        ];
        for entry in bad {
            assert!(
                update_server_toybox_schedules(
                    dir.path(),
                    ServerToyboxSchedulesPatch {
                        custom_buttons: Some(vec![entry.clone()]),
                        ..Default::default()
                    },
                )
                .is_err(),
                "{entry:?}"
            );
        }
        assert!(!sidecar_path(dir.path()).exists());
        // 57 characters still fit.
        assert!(
            update_server_toybox_schedules(
                dir.path(),
                ServerToyboxSchedulesPatch {
                    custom_buttons: Some(vec![button(&"b".repeat(57))]),
                    ..Default::default()
                },
            )
            .is_ok()
        );
    }

    #[test]
    fn a_schedule_saved_before_the_players_condition_reads_as_off() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            sidecar_path(dir.path()),
            json!({
                "version": 1,
                "schedules": [{
                    "id": "s1",
                    "enabled": true,
                    "when": { "type": "interval", "every_minutes": 10 },
                    "action": { "type": "backup" },
                }],
            })
            .to_string(),
        )
        .unwrap();
        let view = read_server_toybox_schedules(dir.path()).unwrap();
        assert_eq!(view.unsupported, 0);
        assert!(!view.schedules[0].only_when_players_online);
    }

    #[test]
    fn random_fun_events_and_custom_button_actions_are_checked() {
        let with_action = |action| ToyboxSchedule {
            action,
            ..daily_restart()
        };
        let ok = [
            ToyboxScheduledAction::RandomFunEvent {
                events: vec!["fireworks".to_string(), "launch".to_string()],
            },
            ToyboxScheduledAction::CustomButton {
                button_id: "b1".to_string(),
            },
        ];
        for action in ok {
            assert_eq!(
                check_schedule(&with_action(action.clone())),
                Ok(()),
                "{action:?}"
            );
        }
        let bad = [
            ToyboxScheduledAction::RandomFunEvent { events: Vec::new() },
            ToyboxScheduledAction::RandomFunEvent {
                events: vec!["confetti".to_string()],
            },
            ToyboxScheduledAction::CustomButton {
                button_id: String::new(),
            },
        ];
        for action in bad {
            assert!(
                check_schedule(&with_action(action.clone())).is_err(),
                "{action:?}"
            );
        }
        // A newer mserve's fun event makes the entry unsupported, not dropped.
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            sidecar_path(dir.path()),
            json!({
                "version": 1,
                "schedules": [{
                    "id": "s1",
                    "when": { "type": "interval", "every_minutes": 10 },
                    "action": { "type": "random-fun-event", "events": ["confetti"] },
                }],
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(
            read_server_toybox_schedules(dir.path())
                .unwrap()
                .unsupported,
            1
        );
    }

    #[test]
    fn times_of_day_are_two_digit_hours_and_minutes() {
        assert_eq!(parse_time_of_day("04:00"), Some((4, 0)));
        assert_eq!(parse_time_of_day("23:59"), Some((23, 59)));
        for bad in ["4:00", "24:00", "12:60", "12-00", "", "aa:bb"] {
            assert_eq!(parse_time_of_day(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_sidecar_that_is_not_json_reads_as_no_schedules() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(sidecar_path(dir.path()), "{ not json").unwrap();
        assert_eq!(
            read_server_toybox_schedules(dir.path()),
            Ok(ServerToyboxSchedules::default())
        );
    }
}
