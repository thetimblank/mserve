//! The scheduler's decisions, without a clock or a server: each `tick` gets
//! the time (monotonic, and the local wall clock) and the players online, and
//! returns what to do ([`Effect`]). The runner (`toybox_scheduler.rs`) feeds
//! it real time and carries the effects out; the tests feed it made-up time.
//!
//! Time rules:
//! - Repeats (announcements, interval schedules) count monotonic time from
//!   when the server came online, or from their last turn. A machine that slept
//!   runs a late repeat once, never a backlog.
//! - A daily schedule fires when the local wall clock passes its `HH:MM`
//!   between two ticks, at most once per calendar day. The first tick only
//!   notes the time, so a time that passed before the server came online (or
//!   while the app was closed) is skipped. When the wall clock jumps between
//!   two close ticks (a DST change, a clock fix) a time it skipped forward over
//!   still runs once, and a time it falls back over doesn't run again that day.
//!   A gap longer than [`MAX_TICK_GAP`] (the machine slept) runs nothing.
//! - "Only when players are online" (announcements, schedules) skips a turn
//!   only when the status ping says no one is on; an unknown count still runs.

use super::buttons::custom_button_lines;
use super::fun::{FUN_VERSION, pick_random_fun_event};
use super::text::{
    BOSSBAR_VERSION, actionbar_command, bossbar_color, bossbar_id, chat_command, clock_text,
    custom_command, describe_seconds, meets_version, message_commands, text_component,
};
use crate::app::support::{
    ServerToyboxSchedules, ToyboxButtonTarget, ToyboxScheduleWhen, ToyboxScheduledAction,
    ToyboxTimer, ToyboxTimerDisplay, parse_time_of_day,
};
use chrono::{Duration as ChronoDuration, NaiveDate, NaiveDateTime, NaiveTime};
use rand::SeedableRng;
use rand::rngs::StdRng;
use serde::Serialize;
use std::collections::HashMap;
use std::time::Duration;

/// Longer than this between two ticks and a daily schedule's time is not run
/// (the machine slept or the process stalled: that would be a backlog).
pub(super) const MAX_TICK_GAP: Duration = Duration::from_secs(120);
/// The most countdowns running at once (each has its own boss bar slot).
pub(super) const MAX_COUNTDOWNS: usize = 5;
/// Seconds left at which a chat countdown speaks.
const CHAT_MILESTONES: [u32; 16] = [
    3600, 1800, 900, 600, 300, 240, 180, 120, 60, 30, 10, 5, 4, 3, 2, 1,
];
/// How often a boss bar is re-shown to everyone online (players who joined).
const BOSSBAR_PLAYERS_EVERY: u32 = 5;
/// The countdown a restart warning runs.
const RESTART_WARNING_NAME: &str = "Server restart";

/// What the scheduler sees at one tick.
#[derive(Debug, Clone)]
pub(super) struct TickInput {
    /// Monotonic time since the scheduler started.
    pub mono: Duration,
    /// The local wall clock.
    pub local: NaiveDateTime,
    /// Unix time in milliseconds, for the countdowns' `endsAt`.
    pub unix_ms: i64,
    /// From the last status ping; `None` when unknown.
    pub players_online: Option<u32>,
    /// The server's Minecraft version, for the command syntax.
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Effect {
    /// A console line through the shared command path (a `stop` counts as a
    /// requested stop there).
    Send(String),
    /// A display line sent every second or so (boss bar, action bar): over
    /// RCON when there is a session, so the console isn't flooded.
    SendQuiet(String),
    /// A custom button's commands for each online player in turn (the runner
    /// reads who is online over RCON). `button` names it in console notes.
    SendForEachPlayer {
        button: String,
        commands: Vec<String>,
    },
    /// A graceful restart through the restart path.
    Restart,
    /// A backup through the automatic backup path.
    Backup,
    /// A line for the server's console in mserve.
    Note(String),
    /// The running countdowns changed (`toybox-timer-state`).
    CountdownsChanged,
}

/// A running countdown, as `toybox-timer-state` and `get_toybox_countdowns` report it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct ToyboxCountdownView {
    pub id: String,
    pub name: String,
    /// The saved timer it was started from, if any.
    pub timer_id: Option<String>,
    pub display: ToyboxTimerDisplay,
    pub color: String,
    pub total_seconds: u32,
    pub remaining_seconds: u32,
    /// When it ends, in Unix milliseconds.
    pub ends_at: i64,
}

#[derive(Debug, Clone)]
struct Countdown {
    id: String,
    timer_id: Option<String>,
    name: String,
    color: String,
    display: ToyboxTimerDisplay,
    end: ToyboxScheduledAction,
    total_secs: u32,
    ends_at: Duration,
    ends_at_unix_ms: i64,
    /// The boss bar slot (1..=MAX_COUNTDOWNS).
    slot: u32,
    /// The display it really uses (the version may not have a boss bar).
    shown_as: Option<ToyboxTimerDisplay>,
    last_shown_secs: Option<u32>,
    last_bossbar_name: Option<String>,
    cancelled: bool,
    /// The warning a scheduled restart counts down (not a timer of the user's).
    restart_warning: bool,
}

impl Countdown {
    fn remaining_secs(&self, mono: Duration) -> u32 {
        let left = self.ends_at.saturating_sub(mono);
        u32::try_from(left.as_millis().div_ceil(1000)).unwrap_or(u32::MAX)
    }

    fn view(&self, mono: Duration) -> ToyboxCountdownView {
        ToyboxCountdownView {
            id: self.id.clone(),
            name: self.name.clone(),
            timer_id: self.timer_id.clone(),
            display: self.display,
            color: self.color.clone(),
            total_seconds: self.total_secs,
            remaining_seconds: self.remaining_secs(mono),
            ends_at: self.ends_at_unix_ms,
        }
    }
}

/// Picks a random fun event's event (and mob). Seeded from the OS; the tests seed it.
#[derive(Debug)]
struct FunRng(StdRng);

impl Default for FunRng {
    fn default() -> Self {
        Self(StdRng::from_entropy())
    }
}

/// One server's scheduler state for one run.
#[derive(Debug, Default)]
pub(super) struct SchedulerCore {
    config: ServerToyboxSchedules,
    /// The previous tick: monotonic, local wall-clock and Unix time.
    last: Option<(Duration, NaiveDateTime, i64)>,
    /// When each repeat (by entry key) last ran, or was first seen.
    anchors: HashMap<String, Duration>,
    /// The day each daily schedule last ran.
    daily_fired: HashMap<String, NaiveDate>,
    countdowns: Vec<Countdown>,
    next_countdown: u64,
    rng: FunRng,
}

fn announcement_key(id: &str) -> String {
    format!("announcement:{id}")
}

fn schedule_key(id: &str) -> String {
    format!("schedule:{id}")
}

fn minutes(every: u32) -> Duration {
    Duration::from_secs(u64::from(every.max(1)) * 60)
}

/// True once per `every` for the repeat `key` (whose first sight starts its clock).
fn take_repeat(
    anchors: &mut HashMap<String, Duration>,
    key: String,
    every: Duration,
    mono: Duration,
) -> bool {
    let anchor = *anchors.entry(key.clone()).or_insert(mono);
    if mono.saturating_sub(anchor) < every {
        return false;
    }
    anchors.insert(key, mono);
    true
}

/// The day a daily `time` falls in `(last, now]`, if it does.
fn daily_occurrence(time: NaiveTime, last: NaiveDateTime, now: NaiveDateTime) -> Option<NaiveDate> {
    if now <= last {
        return None;
    }
    [now.date(), now.date() - ChronoDuration::days(1)]
        .into_iter()
        .find(|day| {
            let at = day.and_time(time);
            last < at && at <= now
        })
}

impl SchedulerCore {
    pub(super) fn new(config: ServerToyboxSchedules) -> Self {
        Self {
            config,
            ..Self::default()
        }
    }

    /// New saved entries. Repeats that are still there keep their clocks.
    pub(super) fn set_config(&mut self, config: ServerToyboxSchedules) {
        let keep: Vec<String> = config
            .announcements
            .iter()
            .filter(|entry| entry.enabled)
            .map(|entry| announcement_key(&entry.id))
            .chain(
                config
                    .schedules
                    .iter()
                    .filter(|entry| entry.enabled)
                    .map(|entry| schedule_key(&entry.id)),
            )
            .collect();
        self.anchors.retain(|key, _| keep.contains(key));
        self.config = config;
    }

    /// A fixed seed for the random fun events (tests).
    #[cfg(test)]
    pub(super) fn seed_rng(&mut self, seed: u64) {
        self.rng = FunRng(StdRng::seed_from_u64(seed));
    }

    pub(super) fn countdowns(&self, mono: Duration) -> Vec<ToyboxCountdownView> {
        self.countdowns
            .iter()
            .filter(|countdown| !countdown.cancelled)
            .map(|countdown| countdown.view(mono))
            .collect()
    }

    fn free_slot(&self) -> Option<u32> {
        (1..=MAX_COUNTDOWNS as u32).find(|slot| self.countdowns.iter().all(|c| c.slot != *slot))
    }

    /// Starts a countdown; it shows from the next tick. Returns its id.
    pub(super) fn start_countdown(
        &mut self,
        timer: &ToyboxTimer,
        from_saved: bool,
        mono: Duration,
        unix_ms: i64,
    ) -> Result<String, String> {
        let slot = self.free_slot().ok_or_else(|| {
            format!("{MAX_COUNTDOWNS} countdowns are already running. Wait for one to end or cancel one.")
        })?;
        self.next_countdown += 1;
        let id = format!("countdown-{}", self.next_countdown);
        let total = Duration::from_secs(u64::from(timer.seconds));
        let name = timer.name.trim();
        self.countdowns.push(Countdown {
            id: id.clone(),
            timer_id: from_saved.then(|| timer.id.clone()),
            name: if name.is_empty() {
                "Timer".to_string()
            } else {
                name.to_string()
            },
            color: timer.color.clone(),
            display: timer.display,
            end: timer.end.clone(),
            total_secs: timer.seconds,
            ends_at: mono + total,
            ends_at_unix_ms: unix_ms + i64::try_from(total.as_millis()).unwrap_or(i64::MAX),
            slot,
            shown_as: None,
            last_shown_secs: None,
            last_bossbar_name: None,
            cancelled: false,
            restart_warning: !from_saved
                && matches!(timer.end, ToyboxScheduledAction::Restart { .. }),
        });
        Ok(id)
    }

    /// Stops a countdown without its end action. False when it isn't running.
    pub(super) fn cancel_countdown(&mut self, id: &str) -> bool {
        match self
            .countdowns
            .iter_mut()
            .find(|c| c.id == id && !c.cancelled)
        {
            Some(countdown) => {
                countdown.cancelled = true;
                true
            }
            None => false,
        }
    }

    /// The run ended: every countdown stops (no end action). True when one was running.
    pub(super) fn end_run(&mut self) -> bool {
        let had = self.countdowns.iter().any(|c| !c.cancelled);
        self.countdowns.clear();
        had
    }

    /// The boss bar slots in use: their bars outlive the run in the world's
    /// data, so the next run takes them down.
    pub(super) fn bossbar_slots(&self) -> Vec<u32> {
        self.countdowns
            .iter()
            .filter(|c| c.shown_as == Some(ToyboxTimerDisplay::Bossbar))
            .map(|c| c.slot)
            .collect()
    }

    pub(super) fn tick(&mut self, input: &TickInput) -> Vec<Effect> {
        let mut effects = Vec::new();
        let version = input.version.as_deref();
        let previous = self.last.replace((input.mono, input.local, input.unix_ms));

        // Announcements.
        let players_known_empty = input.players_online == Some(0);
        for entry in &self.config.announcements {
            let key = announcement_key(&entry.id);
            if !entry.enabled {
                self.anchors.remove(&key);
                continue;
            }
            if !take_repeat(
                &mut self.anchors,
                key,
                minutes(entry.every_minutes),
                input.mono,
            ) {
                continue;
            }
            if entry.only_when_players_online && players_known_empty {
                continue;
            }
            effects.extend(
                message_commands(&entry.message, version)
                    .into_iter()
                    .map(Effect::Send),
            );
        }

        // Schedules.
        let mut due = Vec::new();
        for entry in &self.config.schedules {
            let key = schedule_key(&entry.id);
            if !entry.enabled {
                self.anchors.remove(&key);
                continue;
            }
            let fire = match &entry.when {
                ToyboxScheduleWhen::Interval { every_minutes } => {
                    take_repeat(&mut self.anchors, key, minutes(*every_minutes), input.mono)
                }
                ToyboxScheduleWhen::Daily { time } => {
                    let Some((last_mono, last_local, last_unix_ms)) = previous else {
                        continue;
                    };
                    let Some(at) = parse_time_of_day(time)
                        .and_then(|(hours, minutes)| NaiveTime::from_hms_opt(hours, minutes, 0))
                    else {
                        continue;
                    };
                    // Both clocks: the monotonic one stops while Linux is
                    // suspended, and Unix time (no DST) shows that sleep.
                    let unix_gap = input.unix_ms.abs_diff(last_unix_ms);
                    let close = input.mono.saturating_sub(last_mono) <= MAX_TICK_GAP
                        && unix_gap <= MAX_TICK_GAP.as_millis() as u64;
                    match daily_occurrence(at, last_local, input.local) {
                        Some(day) if close && self.daily_fired.get(&entry.id) != Some(&day) => {
                            self.daily_fired.insert(entry.id.clone(), day);
                            true
                        }
                        _ => false,
                    }
                }
            };
            // The turn is taken either way: an empty server skips it, it doesn't wait.
            if fire && !(entry.only_when_players_online && players_known_empty) {
                due.push(entry.action.clone());
            }
        }
        for action in due {
            self.run_action(&action, false, input, &mut effects);
        }

        self.tick_countdowns(input, &mut effects);
        effects
    }

    /// The effects of `action`. `at_countdown_end` skips a restart's warning.
    fn run_action(
        &mut self,
        action: &ToyboxScheduledAction,
        at_countdown_end: bool,
        input: &TickInput,
        effects: &mut Vec<Effect>,
    ) {
        match action {
            ToyboxScheduledAction::Message { message } => effects.extend(
                message_commands(message, input.version.as_deref())
                    .into_iter()
                    .map(Effect::Send),
            ),
            ToyboxScheduledAction::Restart { warning_minutes } => {
                if at_countdown_end || *warning_minutes == 0 {
                    effects.push(Effect::Restart);
                    return;
                }
                // Two schedules restarting at once warn once.
                if self
                    .countdowns
                    .iter()
                    .any(|c| !c.cancelled && c.restart_warning)
                {
                    effects.push(Effect::Note(
                        "A Toybox schedule's restart was skipped: a restart is already counting down."
                            .to_string(),
                    ));
                    return;
                }
                let warning = ToyboxTimer {
                    id: "restart-warning".to_string(),
                    name: RESTART_WARNING_NAME.to_string(),
                    seconds: warning_minutes * 60,
                    display: ToyboxTimerDisplay::Chat,
                    color: "red".to_string(),
                    end: ToyboxScheduledAction::Restart { warning_minutes: 0 },
                };
                self.start_or_note(&warning, false, input, effects);
            }
            ToyboxScheduledAction::Backup => effects.push(Effect::Backup),
            ToyboxScheduledAction::Command { command } => {
                if let Some(line) = custom_command(command) {
                    effects.push(Effect::Send(line));
                }
            }
            ToyboxScheduledAction::StartTimer { timer_id } => {
                match self
                    .config
                    .timers
                    .iter()
                    .find(|t| &t.id == timer_id)
                    .cloned()
                {
                    Some(timer) => self.start_or_note(&timer, true, input, effects),
                    None => effects.push(Effect::Note(
                        "A Toybox schedule was skipped: the timer it starts was deleted."
                            .to_string(),
                    )),
                }
            }
            ToyboxScheduledAction::RandomFunEvent { events } => {
                let version = input.version.as_deref();
                match pick_random_fun_event(events, version, &mut self.rng.0) {
                    Some(pick) => {
                        effects.push(Effect::Note(format!(
                            "Toybox random fun event: {}.",
                            pick.label
                        )));
                        effects.extend(pick.commands.into_iter().map(Effect::Send));
                    }
                    None if !meets_version(version, FUN_VERSION) => effects.push(Effect::Note(
                        "A Toybox random fun event was skipped: fun events need Minecraft 1.13 or newer."
                            .to_string(),
                    )),
                    None => effects.push(Effect::Note(
                        "A Toybox random fun event was skipped: none of its events can run here."
                            .to_string(),
                    )),
                }
            }
            ToyboxScheduledAction::CustomButton { button_id } => {
                self.run_custom_button(button_id, effects);
            }
        }
    }

    fn run_custom_button(&self, button_id: &str, effects: &mut Vec<Effect>) {
        let Some(button) = self
            .config
            .custom_buttons
            .iter()
            .find(|button| button.id == button_id)
        else {
            effects.push(Effect::Note(
                "A Toybox schedule was skipped: the custom button it runs was deleted.".to_string(),
            ));
            return;
        };
        let name = match button.name.trim() {
            "" => "Custom button".to_string(),
            name => name.to_string(),
        };
        match button.target {
            ToyboxButtonTarget::Player => effects.push(Effect::Note(format!(
                "A Toybox schedule was skipped: \"{name}\" runs for a player you pick, which a schedule can't do."
            ))),
            ToyboxButtonTarget::Each => {
                if button
                    .commands
                    .iter()
                    .any(|command| custom_command(command).is_some())
                {
                    effects.push(Effect::SendForEachPlayer {
                        button: name,
                        commands: button.commands.clone(),
                    });
                } else {
                    effects.push(Effect::Note(format!(
                        "A Toybox schedule was skipped: \"{name}\" has no command."
                    )));
                }
            }
            ToyboxButtonTarget::None => {
                match custom_button_lines(&button.commands, ToyboxButtonTarget::None, None, None) {
                    Some(lines) => effects.extend(lines.into_iter().map(Effect::Send)),
                    None => effects.push(Effect::Note(format!(
                        "A Toybox schedule was skipped: \"{name}\" has no command, or uses {{player}} without a player."
                    ))),
                }
            }
        }
    }

    fn start_or_note(
        &mut self,
        timer: &ToyboxTimer,
        from_saved: bool,
        input: &TickInput,
        effects: &mut Vec<Effect>,
    ) {
        match self.start_countdown(timer, from_saved, input.mono, input.unix_ms) {
            Ok(_) => effects.push(Effect::CountdownsChanged),
            Err(err) => effects.push(Effect::Note(format!(
                "A Toybox schedule could not start \"{}\". {err}",
                timer.name
            ))),
        }
    }

    fn tick_countdowns(&mut self, input: &TickInput, effects: &mut Vec<Effect>) {
        let version = input.version.as_deref();
        let mut ended = Vec::new();
        let mut index = 0;
        while index < self.countdowns.len() {
            let countdown = &mut self.countdowns[index];
            let remaining = countdown.remaining_secs(input.mono);
            if countdown.cancelled || remaining == 0 {
                if countdown.shown_as == Some(ToyboxTimerDisplay::Bossbar) {
                    effects.push(Effect::SendQuiet(format!(
                        "bossbar remove {}",
                        bossbar_id(countdown.slot)
                    )));
                }
                let countdown = self.countdowns.remove(index);
                if !countdown.cancelled {
                    ended.push(countdown.end);
                }
                effects.push(Effect::CountdownsChanged);
                continue;
            }
            show_countdown(countdown, remaining, version, effects);
            index += 1;
        }
        for end in ended {
            self.run_action(&end, true, input, effects);
        }
    }
}

/// The display a countdown can use on this version.
fn effective_display(display: ToyboxTimerDisplay, version: Option<&str>) -> ToyboxTimerDisplay {
    use super::text::ACTIONBAR_VERSION;
    match display {
        ToyboxTimerDisplay::Bossbar if meets_version(version, BOSSBAR_VERSION) => display,
        ToyboxTimerDisplay::Bossbar | ToyboxTimerDisplay::Actionbar
            if meets_version(version, ACTIONBAR_VERSION) =>
        {
            ToyboxTimerDisplay::Actionbar
        }
        _ => ToyboxTimerDisplay::Chat,
    }
}

/// The boss bar's title: whole minutes, then seconds in the last minute.
fn bossbar_title(name: &str, remaining: u32) -> String {
    if remaining > 60 {
        format!("{name}: {} min", remaining.div_ceil(60))
    } else {
        format!("{name}: {remaining} s")
    }
}

fn show_countdown(
    countdown: &mut Countdown,
    remaining: u32,
    version: Option<&str>,
    effects: &mut Vec<Effect>,
) {
    if countdown.last_shown_secs == Some(remaining) {
        return;
    }
    let first = countdown.last_shown_secs.is_none();
    countdown.last_shown_secs = Some(remaining);
    let display = *countdown
        .shown_as
        .get_or_insert_with(|| effective_display(countdown.display, version));
    let name = countdown.name.clone();
    let color = countdown.color.clone();
    match display {
        ToyboxTimerDisplay::Bossbar => {
            let id = bossbar_id(countdown.slot);
            let title = bossbar_title(&name, remaining);
            let component = text_component(&title, &color).unwrap_or_else(|| "\"\"".to_string());
            if first {
                // A bar left by a run that ended mid-countdown would make `add` fail.
                effects.push(Effect::SendQuiet(format!("bossbar remove {id}")));
                effects.push(Effect::SendQuiet(format!("bossbar add {id} {component}")));
                effects.push(Effect::SendQuiet(format!(
                    "bossbar set {id} color {}",
                    bossbar_color(&color)
                )));
                effects.push(Effect::SendQuiet(format!(
                    "bossbar set {id} max {}",
                    countdown.total_secs.max(1)
                )));
                countdown.last_bossbar_name = Some(title);
            } else if countdown.last_bossbar_name.as_deref() != Some(title.as_str()) {
                effects.push(Effect::SendQuiet(format!(
                    "bossbar set {id} name {component}"
                )));
                countdown.last_bossbar_name = Some(title);
            }
            effects.push(Effect::SendQuiet(format!(
                "bossbar set {id} value {remaining}"
            )));
            if first || remaining.is_multiple_of(BOSSBAR_PLAYERS_EVERY) {
                effects.push(Effect::SendQuiet(format!("bossbar set {id} players @a")));
            }
        }
        ToyboxTimerDisplay::Actionbar => {
            let text = format!("{name}: {}", clock_text(remaining));
            if let Some(line) = actionbar_command(&text, &color, version) {
                effects.push(Effect::SendQuiet(line));
            }
        }
        ToyboxTimerDisplay::Chat => {
            if first || CHAT_MILESTONES.contains(&remaining) {
                let text = format!("{name} in {}", describe_seconds(remaining));
                if let Some(line) = chat_command(&text, &color) {
                    effects.push(Effect::Send(line));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::support::{
        ToyboxAnnouncement, ToyboxCustomButton, ToyboxMessage, ToyboxMessageDisplay, ToyboxSchedule,
    };

    /// A made-up clock: monotonic seconds and a local wall-clock time.
    struct Clock {
        mono: Duration,
        local: NaiveDateTime,
        /// Unix time that passed without monotonic time (a Linux suspend).
        slept_ms: i64,
        players: Option<u32>,
        version: Option<String>,
    }

    impl Clock {
        fn at(local: &str) -> Self {
            Self {
                mono: Duration::ZERO,
                local: NaiveDateTime::parse_from_str(local, "%Y-%m-%d %H:%M:%S").unwrap(),
                slept_ms: 0,
                players: Some(1),
                version: Some("1.21.4".to_string()),
            }
        }

        fn input(&self) -> TickInput {
            TickInput {
                mono: self.mono,
                local: self.local,
                unix_ms: 1_000_000 + i64::try_from(self.mono.as_millis()).unwrap() + self.slept_ms,
                players_online: self.players,
                version: self.version.clone(),
            }
        }

        /// Moves both clocks on.
        fn advance(&mut self, seconds: u64) {
            self.mono += Duration::from_secs(seconds);
            self.local += ChronoDuration::seconds(seconds as i64);
        }

        /// Ticks every second for `seconds`, collecting every effect.
        fn run(&mut self, core: &mut SchedulerCore, seconds: u64) -> Vec<Effect> {
            let mut effects = Vec::new();
            for _ in 0..seconds {
                self.advance(1);
                effects.extend(core.tick(&self.input()));
            }
            effects
        }
    }

    fn message(text: &str) -> ToyboxMessage {
        ToyboxMessage {
            text: text.to_string(),
            color: "gold".to_string(),
            display: ToyboxMessageDisplay::Chat,
        }
    }

    fn announcement(every_minutes: u32, only_when_players_online: bool) -> ToyboxAnnouncement {
        ToyboxAnnouncement {
            id: "a1".to_string(),
            enabled: true,
            message: message("Vote!"),
            every_minutes,
            only_when_players_online,
        }
    }

    fn timer(seconds: u32, display: ToyboxTimerDisplay, end: ToyboxScheduledAction) -> ToyboxTimer {
        ToyboxTimer {
            id: "t1".to_string(),
            name: "Event".to_string(),
            seconds,
            display,
            color: "gold".to_string(),
            end,
        }
    }

    fn schedule(when: ToyboxScheduleWhen, action: ToyboxScheduledAction) -> ToyboxSchedule {
        ToyboxSchedule {
            id: "s1".to_string(),
            enabled: true,
            when,
            action,
            only_when_players_online: false,
        }
    }

    fn daily(time: &str, action: ToyboxScheduledAction) -> SchedulerCore {
        SchedulerCore::new(ServerToyboxSchedules {
            schedules: vec![schedule(
                ToyboxScheduleWhen::Daily {
                    time: time.to_string(),
                },
                action,
            )],
            ..Default::default()
        })
    }

    const VOTE: &str = r#"tellraw @a {"text":"Vote!","color":"gold"}"#;

    fn sends(effects: &[Effect]) -> Vec<&str> {
        effects
            .iter()
            .filter_map(|effect| match effect {
                Effect::Send(line) => Some(line.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn an_announcement_repeats_every_n_minutes_from_when_the_server_came_online() {
        let mut core = SchedulerCore::new(ServerToyboxSchedules {
            announcements: vec![announcement(10, false)],
            ..Default::default()
        });
        let mut clock = Clock::at("2026-12-20 12:00:00");
        assert!(core.tick(&clock.input()).is_empty());
        assert!(sends(&clock.run(&mut core, 599)).is_empty());
        assert_eq!(sends(&clock.run(&mut core, 1)), vec![VOTE]);
        assert!(sends(&clock.run(&mut core, 599)).is_empty());
        assert_eq!(sends(&clock.run(&mut core, 1)), vec![VOTE]);
    }

    #[test]
    fn an_announcement_for_players_skips_a_turn_on_an_empty_server() {
        let mut core = SchedulerCore::new(ServerToyboxSchedules {
            announcements: vec![announcement(1, true)],
            ..Default::default()
        });
        let mut clock = Clock::at("2026-12-20 12:00:00");
        clock.players = Some(0);
        core.tick(&clock.input());
        assert!(sends(&clock.run(&mut core, 60)).is_empty());
        // An unknown count can't prove the server is empty.
        clock.players = None;
        assert_eq!(sends(&clock.run(&mut core, 60)), vec![VOTE]);
        clock.players = Some(3);
        assert_eq!(sends(&clock.run(&mut core, 60)), vec![VOTE]);
    }

    #[test]
    fn a_disabled_announcement_starts_its_clock_again_when_turned_back_on() {
        let mut on = ServerToyboxSchedules {
            announcements: vec![announcement(1, false)],
            ..Default::default()
        };
        let mut core = SchedulerCore::new(on.clone());
        let mut clock = Clock::at("2026-12-20 12:00:00");
        core.tick(&clock.input());
        on.announcements[0].enabled = false;
        core.set_config(on.clone());
        assert!(sends(&clock.run(&mut core, 120)).is_empty());
        on.announcements[0].enabled = true;
        core.set_config(on);
        assert!(sends(&clock.run(&mut core, 60)).is_empty());
        assert_eq!(sends(&clock.run(&mut core, 1)), vec![VOTE]);
    }

    #[test]
    fn a_daily_schedule_runs_once_when_the_clock_passes_its_time() {
        let mut core = daily("04:00", ToyboxScheduledAction::Backup);
        let mut clock = Clock::at("2026-12-20 03:59:58");
        core.tick(&clock.input());
        assert!(clock.run(&mut core, 1).is_empty());
        assert_eq!(clock.run(&mut core, 1), vec![Effect::Backup]);
        assert!(clock.run(&mut core, 3600).is_empty());
        // The next day.
        clock.advance(24 * 3600 - 3600 - 5);
        core.tick(&clock.input());
        assert!(clock.run(&mut core, 4).is_empty());
        assert_eq!(clock.run(&mut core, 1), vec![Effect::Backup]);
    }

    #[test]
    fn a_daily_time_that_passed_before_the_server_came_online_is_skipped() {
        let mut core = daily("04:00", ToyboxScheduledAction::Backup);
        // The app was closed at 04:00 and the server came online at 04:30.
        let mut clock = Clock::at("2026-12-20 04:30:00");
        assert!(core.tick(&clock.input()).is_empty());
        assert!(clock.run(&mut core, 3600).is_empty());
    }

    #[test]
    fn a_long_gap_between_ticks_runs_no_backlog() {
        let mut core = daily("04:00", ToyboxScheduledAction::Backup);
        let mut clock = Clock::at("2026-12-20 03:00:00");
        core.tick(&clock.input());
        // The machine slept from 03:00 to 09:00.
        clock.advance(6 * 3600);
        assert!(core.tick(&clock.input()).is_empty());
    }

    #[test]
    fn a_suspend_the_monotonic_clock_missed_runs_no_backlog_either() {
        let mut core = daily("04:00", ToyboxScheduledAction::Backup);
        let mut clock = Clock::at("2026-12-20 03:00:00");
        core.tick(&clock.input());
        // Linux: CLOCK_MONOTONIC stops while suspended from 03:00 to 09:00.
        clock.mono += Duration::from_secs(1);
        clock.local += ChronoDuration::hours(6);
        clock.slept_ms += 6 * 3600 * 1000;
        assert!(core.tick(&clock.input()).is_empty());
    }

    #[test]
    fn a_dst_jump_forward_still_runs_the_skipped_time_once() {
        let mut core = daily("02:30", ToyboxScheduledAction::Backup);
        let mut clock = Clock::at("2026-03-29 01:59:59");
        core.tick(&clock.input());
        // One real second later the wall clock reads 03:00:00.
        clock.mono += Duration::from_secs(1);
        clock.local =
            NaiveDateTime::parse_from_str("2026-03-29 03:00:00", "%Y-%m-%d %H:%M:%S").unwrap();
        assert_eq!(core.tick(&clock.input()), vec![Effect::Backup]);
    }

    #[test]
    fn a_dst_fall_back_does_not_run_a_time_twice() {
        let mut core = daily("02:30", ToyboxScheduledAction::Backup);
        let mut clock = Clock::at("2026-10-25 02:29:59");
        core.tick(&clock.input());
        assert_eq!(clock.run(&mut core, 1), vec![Effect::Backup]);
        // At 03:00 the wall clock goes back to 02:00 and passes 02:30 again.
        clock.advance(1799);
        core.tick(&clock.input());
        clock.mono += Duration::from_secs(1);
        clock.local =
            NaiveDateTime::parse_from_str("2026-10-25 02:00:00", "%Y-%m-%d %H:%M:%S").unwrap();
        assert!(core.tick(&clock.input()).is_empty());
        assert!(clock.run(&mut core, 3600).is_empty());
    }

    #[test]
    fn an_interval_schedule_runs_every_n_hours() {
        let mut core = SchedulerCore::new(ServerToyboxSchedules {
            schedules: vec![schedule(
                ToyboxScheduleWhen::Interval { every_minutes: 120 },
                ToyboxScheduledAction::Command {
                    command: "/save-all".to_string(),
                },
            )],
            ..Default::default()
        });
        let mut clock = Clock::at("2026-12-20 12:00:00");
        core.tick(&clock.input());
        assert!(clock.run(&mut core, 2 * 3600 - 1).is_empty());
        assert_eq!(
            clock.run(&mut core, 1),
            vec![Effect::Send("save-all".to_string())]
        );
        assert!(clock.run(&mut core, 2 * 3600 - 1).is_empty());
        assert_eq!(
            clock.run(&mut core, 1),
            vec![Effect::Send("save-all".to_string())]
        );
    }

    #[test]
    fn a_chat_countdown_speaks_at_its_milestones_then_runs_its_end() {
        let mut core = SchedulerCore::default();
        let mut clock = Clock::at("2026-12-20 12:00:00");
        core.tick(&clock.input());
        let end = ToyboxScheduledAction::Message {
            message: message("Go!"),
        };
        core.start_countdown(
            &timer(120, ToyboxTimerDisplay::Chat, end),
            true,
            clock.mono,
            0,
        )
        .unwrap();

        let effects = clock.run(&mut core, 121);
        let said: Vec<&str> = sends(&effects);
        let expected: Vec<String> = [
            "Event in 2 minutes",
            "Event in 1 minute",
            "Event in 30 seconds",
            "Event in 10 seconds",
            "Event in 5 seconds",
            "Event in 4 seconds",
            "Event in 3 seconds",
            "Event in 2 seconds",
            "Event in 1 second",
        ]
        .iter()
        .map(|text| format!(r#"tellraw @a {{"text":"{text}","color":"gold"}}"#))
        .chain([r#"tellraw @a {"text":"Go!","color":"gold"}"#.to_string()])
        .collect();
        assert_eq!(said, expected);
        assert!(effects.contains(&Effect::CountdownsChanged));
        assert!(core.countdowns(clock.mono).is_empty());
    }

    #[test]
    fn a_bossbar_countdown_fills_a_bar_and_takes_it_down_at_the_end() {
        let mut core = SchedulerCore::default();
        let mut clock = Clock::at("2026-12-20 12:00:00");
        core.start_countdown(
            &timer(
                10,
                ToyboxTimerDisplay::Bossbar,
                ToyboxScheduledAction::Backup,
            ),
            true,
            clock.mono,
            0,
        )
        .unwrap();
        let first = core.tick(&clock.input());
        let id = "mserve:toybox_countdown_1";
        assert_eq!(
            first,
            vec![
                Effect::SendQuiet(format!("bossbar remove {id}")),
                Effect::SendQuiet(format!(
                    r#"bossbar add {id} {{"text":"Event: 10 s","color":"gold"}}"#
                )),
                Effect::SendQuiet(format!("bossbar set {id} color red")),
                Effect::SendQuiet(format!("bossbar set {id} max 10")),
                Effect::SendQuiet(format!("bossbar set {id} value 10")),
                Effect::SendQuiet(format!("bossbar set {id} players @a")),
            ]
        );
        assert_eq!(core.bossbar_slots(), vec![1]);
        let rest = clock.run(&mut core, 10);
        assert!(rest.contains(&Effect::SendQuiet(format!("bossbar set {id} value 1"))));
        let tail: Vec<_> = rest.iter().rev().take(3).rev().cloned().collect();
        assert_eq!(
            tail,
            vec![
                Effect::SendQuiet(format!("bossbar remove {id}")),
                Effect::CountdownsChanged,
                Effect::Backup,
            ]
        );
    }

    #[test]
    fn a_bossbar_falls_back_to_the_action_bar_then_chat_on_old_versions() {
        assert_eq!(
            effective_display(ToyboxTimerDisplay::Bossbar, Some("1.12.2")),
            ToyboxTimerDisplay::Actionbar
        );
        assert_eq!(
            effective_display(ToyboxTimerDisplay::Bossbar, Some("1.10")),
            ToyboxTimerDisplay::Chat
        );
        assert_eq!(
            effective_display(ToyboxTimerDisplay::Actionbar, Some("1.11")),
            ToyboxTimerDisplay::Actionbar
        );
        assert_eq!(
            effective_display(ToyboxTimerDisplay::Bossbar, None),
            ToyboxTimerDisplay::Bossbar
        );
    }

    #[test]
    fn an_action_bar_countdown_updates_every_second() {
        let mut core = SchedulerCore::default();
        let mut clock = Clock::at("2026-12-20 12:00:00");
        core.start_countdown(
            &timer(
                65,
                ToyboxTimerDisplay::Actionbar,
                ToyboxScheduledAction::Backup,
            ),
            true,
            clock.mono,
            0,
        )
        .unwrap();
        assert_eq!(
            core.tick(&clock.input()),
            vec![Effect::SendQuiet(
                r#"title @a actionbar {"text":"Event: 1:05","color":"gold"}"#.to_string()
            )]
        );
        // Twice in one second shows once.
        clock.mono += Duration::from_millis(400);
        assert!(core.tick(&clock.input()).is_empty());
        assert_eq!(clock.run(&mut core, 3).len(), 3);
    }

    #[test]
    fn a_scheduled_restart_warns_first_then_restarts() {
        let mut core = daily(
            "04:00",
            ToyboxScheduledAction::Restart { warning_minutes: 5 },
        );
        let mut clock = Clock::at("2026-12-20 03:59:59");
        core.tick(&clock.input());
        let start = clock.run(&mut core, 1);
        assert!(start.contains(&Effect::CountdownsChanged));
        assert!(!start.contains(&Effect::Restart));
        assert_eq!(
            sends(&start),
            vec![r#"tellraw @a {"text":"Server restart in 5 minutes","color":"red"}"#]
        );
        assert_eq!(core.countdowns(clock.mono)[0].name, "Server restart");
        assert_eq!(core.countdowns(clock.mono)[0].timer_id, None);
        let rest = clock.run(&mut core, 300);
        assert_eq!(
            sends(&rest)[0],
            r#"tellraw @a {"text":"Server restart in 4 minutes","color":"red"}"#
        );
        assert_eq!(rest.iter().filter(|e| **e == Effect::Restart).count(), 1);
        assert_eq!(rest.last(), Some(&Effect::Restart));
    }

    #[test]
    fn a_users_timer_that_ends_in_a_restart_does_not_swallow_a_scheduled_restart() {
        let mut core = daily(
            "04:00",
            ToyboxScheduledAction::Restart { warning_minutes: 5 },
        );
        let mut clock = Clock::at("2026-12-20 03:59:59");
        core.tick(&clock.input());
        let user_restart = timer(
            3600,
            ToyboxTimerDisplay::Chat,
            ToyboxScheduledAction::Restart { warning_minutes: 0 },
        );
        core.start_countdown(&user_restart, true, clock.mono, 0)
            .unwrap();
        clock.run(&mut core, 1);
        let names: Vec<String> = core
            .countdowns(clock.mono)
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(
            names,
            vec!["Event".to_string(), "Server restart".to_string()]
        );
    }

    #[test]
    fn two_scheduled_restarts_at_once_warn_once() {
        let restart = ToyboxScheduledAction::Restart { warning_minutes: 5 };
        let at_four = |id: &str| ToyboxSchedule {
            id: id.to_string(),
            ..schedule(
                ToyboxScheduleWhen::Daily {
                    time: "04:00".to_string(),
                },
                restart.clone(),
            )
        };
        let mut core = SchedulerCore::new(ServerToyboxSchedules {
            schedules: vec![at_four("s1"), at_four("s2")],
            ..Default::default()
        });
        let mut clock = Clock::at("2026-12-20 03:59:59");
        core.tick(&clock.input());
        let effects = clock.run(&mut core, 1);
        assert_eq!(core.countdowns(clock.mono).len(), 1);
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, Effect::Note(_)))
        );
    }

    #[test]
    fn a_restart_without_a_warning_restarts_at_once() {
        let mut core = daily(
            "04:00",
            ToyboxScheduledAction::Restart { warning_minutes: 0 },
        );
        let mut clock = Clock::at("2026-12-20 03:59:59");
        core.tick(&clock.input());
        assert_eq!(clock.run(&mut core, 1), vec![Effect::Restart]);
    }

    #[test]
    fn a_schedule_starts_a_saved_timer() {
        let mut core = SchedulerCore::new(ServerToyboxSchedules {
            timers: vec![timer(
                30,
                ToyboxTimerDisplay::Chat,
                ToyboxScheduledAction::Backup,
            )],
            schedules: vec![schedule(
                ToyboxScheduleWhen::Interval { every_minutes: 1 },
                ToyboxScheduledAction::StartTimer {
                    timer_id: "t1".to_string(),
                },
            )],
            ..Default::default()
        });
        let mut clock = Clock::at("2026-12-20 12:00:00");
        core.tick(&clock.input());
        clock.run(&mut core, 60);
        let running = core.countdowns(clock.mono);
        assert_eq!(running.len(), 1);
        assert_eq!(running[0].timer_id.as_deref(), Some("t1"));
        assert_eq!(running[0].remaining_seconds, 30);
    }

    #[test]
    fn cancelling_takes_the_countdown_down_without_its_end_action() {
        let mut core = SchedulerCore::default();
        let mut clock = Clock::at("2026-12-20 12:00:00");
        let id = core
            .start_countdown(
                &timer(
                    30,
                    ToyboxTimerDisplay::Bossbar,
                    ToyboxScheduledAction::Backup,
                ),
                true,
                clock.mono,
                0,
            )
            .unwrap();
        core.tick(&clock.input());
        assert!(core.cancel_countdown(&id));
        assert!(core.countdowns(clock.mono).is_empty());
        let effects = clock.run(&mut core, 40);
        assert_eq!(
            effects,
            vec![
                Effect::SendQuiet("bossbar remove mserve:toybox_countdown_1".to_string()),
                Effect::CountdownsChanged,
            ]
        );
        assert!(!core.cancel_countdown(&id));
    }

    #[test]
    fn the_end_of_the_run_ends_every_countdown_without_its_action() {
        let mut core = SchedulerCore::default();
        let clock = Clock::at("2026-12-20 12:00:00");
        core.start_countdown(
            &timer(30, ToyboxTimerDisplay::Chat, ToyboxScheduledAction::Backup),
            true,
            clock.mono,
            0,
        )
        .unwrap();
        assert!(core.end_run());
        assert!(core.countdowns(clock.mono).is_empty());
        assert!(!core.end_run());
    }

    #[test]
    fn countdowns_are_capped_and_report_when_they_end() {
        let mut core = SchedulerCore::default();
        let t = timer(30, ToyboxTimerDisplay::Chat, ToyboxScheduledAction::Backup);
        for _ in 0..MAX_COUNTDOWNS {
            core.start_countdown(&t, true, Duration::ZERO, 5_000)
                .unwrap();
        }
        assert!(
            core.start_countdown(&t, true, Duration::ZERO, 5_000)
                .is_err()
        );
        let view = &core.countdowns(Duration::from_millis(1500))[0];
        assert_eq!(view.remaining_seconds, 29);
        assert_eq!(view.total_seconds, 30);
        assert_eq!(view.ends_at, 35_000);
    }

    fn every_minute(
        action: ToyboxScheduledAction,
        only_when_players_online: bool,
    ) -> ToyboxSchedule {
        ToyboxSchedule {
            only_when_players_online,
            ..schedule(ToyboxScheduleWhen::Interval { every_minutes: 1 }, action)
        }
    }

    fn backup_every_minute(only_when_players_online: bool) -> SchedulerCore {
        SchedulerCore::new(ServerToyboxSchedules {
            schedules: vec![every_minute(
                ToyboxScheduledAction::Backup,
                only_when_players_online,
            )],
            ..Default::default()
        })
    }

    #[test]
    fn a_schedule_for_players_skips_a_turn_on_an_empty_server() {
        let mut core = backup_every_minute(true);
        let mut clock = Clock::at("2026-12-20 12:00:00");
        clock.players = Some(0);
        core.tick(&clock.input());
        assert!(clock.run(&mut core, 60).is_empty());
        // The skipped turn isn't made up when someone joins: the next one is a minute later.
        clock.players = Some(2);
        assert!(clock.run(&mut core, 59).is_empty());
        assert_eq!(clock.run(&mut core, 1), vec![Effect::Backup]);
        // An unknown count can't prove the server is empty.
        clock.players = None;
        assert_eq!(clock.run(&mut core, 60), vec![Effect::Backup]);
    }

    #[test]
    fn a_schedule_without_the_condition_runs_on_an_empty_server() {
        let mut core = backup_every_minute(false);
        let mut clock = Clock::at("2026-12-20 12:00:00");
        clock.players = Some(0);
        core.tick(&clock.input());
        assert_eq!(clock.run(&mut core, 60), vec![Effect::Backup]);
    }

    #[test]
    fn a_daily_schedule_for_players_is_skipped_for_the_day_on_an_empty_server() {
        let mut core = SchedulerCore::new(ServerToyboxSchedules {
            schedules: vec![ToyboxSchedule {
                only_when_players_online: true,
                ..schedule(
                    ToyboxScheduleWhen::Daily {
                        time: "04:00".to_string(),
                    },
                    ToyboxScheduledAction::Backup,
                )
            }],
            ..Default::default()
        });
        let mut clock = Clock::at("2026-12-20 03:59:59");
        clock.players = Some(0);
        core.tick(&clock.input());
        assert!(clock.run(&mut core, 1).is_empty());
        clock.players = Some(1);
        assert!(clock.run(&mut core, 3600).is_empty());
    }

    fn random_events(events: &[&str]) -> ToyboxScheduledAction {
        ToyboxScheduledAction::RandomFunEvent {
            events: events.iter().map(|event| event.to_string()).collect(),
        }
    }

    #[test]
    fn a_random_fun_event_runs_one_of_its_events_with_a_note() {
        let mut core = SchedulerCore::new(ServerToyboxSchedules {
            schedules: vec![every_minute(random_events(&["launch"]), true)],
            ..Default::default()
        });
        core.seed_rng(3);
        let mut clock = Clock::at("2026-12-20 12:00:00");
        core.tick(&clock.input());
        let effects = clock.run(&mut core, 60);
        assert_eq!(
            effects,
            vec![
                Effect::Note("Toybox random fun event: Launch.".to_string()),
                Effect::Send("effect give @a levitation 1 10 true".to_string()),
                Effect::Send("effect give @a slow_falling 8 0 true".to_string()),
            ]
        );
    }

    #[test]
    fn random_fun_events_pick_only_from_the_enabled_events() {
        let mut core = SchedulerCore::new(ServerToyboxSchedules {
            schedules: vec![every_minute(
                random_events(&["fireworks", "mob-drop"]),
                false,
            )],
            ..Default::default()
        });
        core.seed_rng(11);
        let mut clock = Clock::at("2026-12-20 12:00:00");
        core.tick(&clock.input());
        let mut labels = std::collections::HashSet::new();
        for _ in 0..40 {
            for effect in clock.run(&mut core, 60) {
                match effect {
                    Effect::Note(note) => {
                        labels.insert(note);
                    }
                    Effect::Send(line) => assert!(
                        line.contains("summon firework_rocket") || line.contains("~5 "),
                        "{line}"
                    ),
                    other => panic!("{other:?}"),
                }
            }
        }
        let expected: std::collections::HashSet<String> = [
            "Toybox random fun event: Fireworks.".to_string(),
            "Toybox random fun event: Mob drop.".to_string(),
        ]
        .into();
        assert_eq!(labels, expected);
    }

    #[test]
    fn a_random_fun_event_on_an_old_server_runs_nothing_and_says_why() {
        let mut core = SchedulerCore::new(ServerToyboxSchedules {
            schedules: vec![every_minute(random_events(&["fireworks"]), false)],
            ..Default::default()
        });
        let mut clock = Clock::at("2026-12-20 12:00:00");
        clock.version = Some("1.12.2".to_string());
        core.tick(&clock.input());
        let effects = clock.run(&mut core, 60);
        assert_eq!(effects.len(), 1);
        assert!(matches!(&effects[0], Effect::Note(note) if note.contains("1.13")));
    }

    fn custom_button(
        id: &str,
        target: ToyboxButtonTarget,
        commands: &[&str],
    ) -> ToyboxCustomButton {
        ToyboxCustomButton {
            id: id.to_string(),
            name: format!("Button {id}"),
            color: "aqua".to_string(),
            commands: commands.iter().map(|command| command.to_string()).collect(),
            target,
            confirm: false,
        }
    }

    fn run_button(buttons: Vec<ToyboxCustomButton>, button_id: &str) -> Vec<Effect> {
        let mut core = SchedulerCore::new(ServerToyboxSchedules {
            schedules: vec![every_minute(
                ToyboxScheduledAction::CustomButton {
                    button_id: button_id.to_string(),
                },
                false,
            )],
            custom_buttons: buttons,
            ..Default::default()
        });
        let mut clock = Clock::at("2026-12-20 12:00:00");
        core.tick(&clock.input());
        clock.run(&mut core, 60)
    }

    #[test]
    fn a_schedule_runs_a_custom_button() {
        let buttons = vec![
            custom_button(
                "none",
                ToyboxButtonTarget::None,
                &["/time set day", "", "weather clear"],
            ),
            custom_button("each", ToyboxButtonTarget::Each, &["give {player} cake"]),
            custom_button("pick", ToyboxButtonTarget::Player, &["give {player} cake"]),
            custom_button("bad", ToyboxButtonTarget::None, &["give {player} cake"]),
        ];
        assert_eq!(
            run_button(buttons.clone(), "none"),
            vec![
                Effect::Send("time set day".to_string()),
                Effect::Send("weather clear".to_string()),
            ]
        );
        assert_eq!(
            run_button(buttons.clone(), "each"),
            vec![Effect::SendForEachPlayer {
                button: "Button each".to_string(),
                commands: vec!["give {player} cake".to_string()],
            }]
        );
        for skipped in ["pick", "bad", "deleted"] {
            let effects = run_button(buttons.clone(), skipped);
            assert_eq!(effects.len(), 1, "{skipped}");
            assert!(matches!(&effects[0], Effect::Note(_)), "{skipped}");
        }
    }

    #[test]
    fn a_countdown_can_end_with_a_custom_button() {
        let mut core = SchedulerCore::new(ServerToyboxSchedules {
            custom_buttons: vec![custom_button("b1", ToyboxButtonTarget::None, &["say done"])],
            ..Default::default()
        });
        let mut clock = Clock::at("2026-12-20 12:00:00");
        core.tick(&clock.input());
        core.start_countdown(
            &timer(
                5,
                ToyboxTimerDisplay::Actionbar,
                ToyboxScheduledAction::CustomButton {
                    button_id: "b1".to_string(),
                },
            ),
            true,
            clock.mono,
            0,
        )
        .unwrap();
        let effects = clock.run(&mut core, 6);
        assert_eq!(sends(&effects), vec!["say done"]);
    }
}
