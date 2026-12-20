//! The console commands the scheduler sends: messages as text components
//! (`tellraw`, `title`), the countdown displays (boss bar, action bar, chat)
//! and custom commands, each made safe for one console line.
//!
//! Text components are written as JSON through `serde_json`, so a quote or a
//! backslash in a message is escaped and can't end the component early. The
//! only escapes that produces (after control characters are removed) are `\"`
//! and `\\`, which 1.21.5+ also reads, where commands take SNBT components.

use crate::app::support::{MAX_MESSAGE_LEN, TEXT_COLORS, ToyboxMessage, ToyboxMessageDisplay};

/// `title` (1.8), the `actionbar` title (1.11) and `bossbar` (1.13).
pub(super) const TITLE_VERSION: (u32, u32) = (1, 8);
pub(super) const ACTIONBAR_VERSION: (u32, u32) = (1, 11);
pub(super) const BOSSBAR_VERSION: (u32, u32) = (1, 13);

/// The first `major.minor[.patch]` in a version text ("Paper 1.20.4" → (1,
/// 20, 4); a year-based "26.1" → (26, 1, 0)).
fn primary_version(version: &str) -> Option<(u32, u32, u32)> {
    version
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .find_map(|token| {
            let mut parts = token.split('.');
            let major = parts.next()?.parse().ok()?;
            let minor = parts.next()?.parse().ok()?;
            let patch = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
            Some((major, minor, patch))
        })
}

/// True when `version` is `min` or newer. An unknown version passes, like the
/// frontend's `meetsMinVersion`: every version mserve can download is recent.
pub(super) fn meets_version(version: Option<&str>, min: (u32, u32)) -> bool {
    meets_patch_version(version, (min.0, min.1, 0))
}

/// [`meets_version`] down to the patch release (1.20.5).
pub(super) fn meets_patch_version(version: Option<&str>, min: (u32, u32, u32)) -> bool {
    version
        .and_then(primary_version)
        .is_none_or(|have| have >= min)
}

/// Text made safe for one console line: control characters (a line break
/// would end the command and start another) and Unicode line separators
/// become spaces, whitespace collapses, and the result is capped at `max`
/// characters.
pub(super) fn sanitize_line(text: &str, max: usize) -> String {
    let spaced: String = text
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                c
            }
        })
        .collect();
    let collapsed = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed
        .chars()
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

fn safe_color(color: &str) -> &str {
    if TEXT_COLORS.contains(&color) {
        color
    } else {
        "white"
    }
}

/// A JSON text component, or `None` when nothing is left of the text.
pub(super) fn text_component(text: &str, color: &str) -> Option<String> {
    let clean = sanitize_line(text, MAX_MESSAGE_LEN);
    if clean.is_empty() {
        return None;
    }
    // Built by hand for a fixed key order; the text goes through serde_json.
    let text = serde_json::to_string(&clean).ok()?;
    Some(format!(
        r#"{{"text":{text},"color":"{}"}}"#,
        safe_color(color)
    ))
}

pub(super) fn chat_command(text: &str, color: &str) -> Option<String> {
    text_component(text, color).map(|component| format!("tellraw @a {component}"))
}

pub(super) fn actionbar_command(text: &str, color: &str, version: Option<&str>) -> Option<String> {
    if !meets_version(version, ACTIONBAR_VERSION) {
        return chat_command(text, color);
    }
    text_component(text, color).map(|component| format!("title @a actionbar {component}"))
}

/// The commands that show a message to everyone, in the display the server's
/// version has (chat when it is too old for a title or the action bar).
pub(super) fn message_commands(message: &ToyboxMessage, version: Option<&str>) -> Vec<String> {
    let line = match message.display {
        ToyboxMessageDisplay::Chat => chat_command(&message.text, &message.color),
        ToyboxMessageDisplay::Title if meets_version(version, TITLE_VERSION) => {
            text_component(&message.text, &message.color)
                .map(|component| format!("title @a title {component}"))
        }
        ToyboxMessageDisplay::Title => chat_command(&message.text, &message.color),
        ToyboxMessageDisplay::Actionbar => {
            actionbar_command(&message.text, &message.color, version)
        }
    };
    line.into_iter().collect()
}

/// A custom command as one console line (leading slashes dropped), or `None`
/// when it is blank.
pub(super) fn custom_command(command: &str) -> Option<String> {
    let line = sanitize_line(command, crate::app::support::MAX_COMMAND_LEN);
    let line = line.trim_start_matches('/').trim();
    (!line.is_empty()).then(|| line.to_string())
}

/// The boss bar color closest to a text color.
pub(super) fn bossbar_color(color: &str) -> &'static str {
    match color {
        "red" | "dark_red" | "gold" => "red",
        "yellow" => "yellow",
        "green" | "dark_green" => "green",
        "aqua" | "dark_aqua" | "blue" | "dark_blue" => "blue",
        "light_purple" => "pink",
        "dark_purple" => "purple",
        _ => "white",
    }
}

/// A countdown's boss bar id (a resource location).
pub(super) fn bossbar_id(slot: u32) -> String {
    format!("mserve:toybox_countdown_{slot}")
}

/// "5 minutes", "1 minute", "30 seconds".
pub(super) fn describe_seconds(seconds: u32) -> String {
    let plural = |n: u32, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
    if seconds >= 3600 && seconds.is_multiple_of(3600) {
        plural(seconds / 3600, "hour")
    } else if seconds >= 60 {
        plural(seconds.div_ceil(60), "minute")
    } else {
        plural(seconds, "second")
    }
}

/// "4:59", "1:02:03".
pub(super) fn clock_text(seconds: u32) -> String {
    let (hours, minutes, secs) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes}:{secs:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(text: &str, display: ToyboxMessageDisplay) -> ToyboxMessage {
        ToyboxMessage {
            text: text.to_string(),
            color: "gold".to_string(),
            display,
        }
    }

    #[test]
    fn quotes_and_backslashes_stay_inside_the_component() {
        assert_eq!(
            chat_command(r#"Say "hi" \ bye"#, "gold").unwrap(),
            r#"tellraw @a {"text":"Say \"hi\" \\ bye","color":"gold"}"#
        );
        // `"}` can't close the component and add a key.
        let line = chat_command(r#"x"},"clickEvent":{"#, "red").unwrap();
        let parsed: serde_json::Value =
            serde_json::from_str(line.strip_prefix("tellraw @a ").unwrap()).unwrap();
        assert_eq!(parsed.as_object().unwrap().len(), 2);
    }

    #[test]
    fn line_breaks_never_reach_the_console() {
        let line = chat_command("one\ntwo\r\nthree\u{2028}four", "white").unwrap();
        assert!(!line.contains(['\n', '\r', '\u{2028}']));
        assert!(line.contains("one two three four"));
        assert_eq!(chat_command(" \n\t ", "white"), None);
        assert_eq!(
            custom_command("say hi\nstop").as_deref(),
            Some("say hi stop")
        );
        assert_eq!(
            custom_command("  /time set day ").as_deref(),
            Some("time set day")
        );
        assert_eq!(custom_command(" / "), None);
    }

    #[test]
    fn an_unknown_color_falls_back_to_white_and_text_is_capped() {
        assert!(
            chat_command("hi", "#ff0000")
                .unwrap()
                .contains(r#""color":"white""#)
        );
        let long = "a".repeat(400);
        let component = text_component(&long, "white").unwrap();
        assert!(component.contains(&"a".repeat(MAX_MESSAGE_LEN)));
        assert!(!component.contains(&"a".repeat(MAX_MESSAGE_LEN + 1)));
    }

    #[test]
    fn titles_and_the_action_bar_fall_back_to_chat_on_old_versions() {
        let title = message("Hello", ToyboxMessageDisplay::Title);
        assert_eq!(
            message_commands(&title, Some("1.8.9")),
            vec![r#"title @a title {"text":"Hello","color":"gold"}"#]
        );
        assert_eq!(
            message_commands(&title, Some("1.7.10")),
            vec![r#"tellraw @a {"text":"Hello","color":"gold"}"#]
        );
        let bar = message("Hello", ToyboxMessageDisplay::Actionbar);
        assert!(message_commands(&bar, Some("Paper 1.11.2"))[0].starts_with("title @a actionbar "));
        assert!(message_commands(&bar, Some("1.10.2"))[0].starts_with("tellraw @a "));
        // Unknown and year-based versions are new.
        assert!(message_commands(&bar, None)[0].starts_with("title @a actionbar "));
        assert!(message_commands(&bar, Some("26.1"))[0].starts_with("title @a actionbar "));
        assert!(meets_version(Some("1.13"), BOSSBAR_VERSION));
        assert!(!meets_version(Some("1.12.2"), BOSSBAR_VERSION));
    }

    #[test]
    fn patch_releases_are_compared_too() {
        assert!(meets_patch_version(Some("1.20.5"), (1, 20, 5)));
        assert!(meets_patch_version(Some("Paper 1.21"), (1, 20, 5)));
        assert!(!meets_patch_version(Some("1.20.4"), (1, 20, 5)));
        assert!(!meets_patch_version(Some("1.20"), (1, 20, 5)));
        assert!(meets_patch_version(Some("26.1"), (1, 20, 5)));
        assert!(meets_patch_version(None, (1, 20, 5)));
    }

    #[test]
    fn durations_read_naturally() {
        assert_eq!(describe_seconds(300), "5 minutes");
        assert_eq!(describe_seconds(60), "1 minute");
        assert_eq!(describe_seconds(90), "2 minutes");
        assert_eq!(describe_seconds(7200), "2 hours");
        assert_eq!(describe_seconds(1), "1 second");
        assert_eq!(clock_text(299), "4:59");
        assert_eq!(clock_text(3723), "1:02:03");
    }
}
