//! The console lines a custom button sends (`custom_buttons` in
//! `.mserve-toybox.json`), for a schedule or a countdown's end that runs one.
//! The app runs buttons with `src/lib/toybox/custom-buttons.ts`
//! (`buildCustomButtonCommands`); both are tested against the shared vectors
//! in `src/lib/toybox/toybox-command-vectors.json`.
//!
//! Each command becomes one console line (`custom_command`: control characters
//! out, leading slashes dropped, capped). `{player}` is replaced by a valid
//! player name: the picked one for a `player` button, each online player in
//! turn for an `each` button. A `none` button that uses `{player}` doesn't run.

use super::text::custom_command;
use crate::app::support::{ToyboxButtonTarget, is_valid_player_name};

/// Replaced by a player's name in a button's commands.
pub(super) const PLAYER_PLACEHOLDER: &str = "{player}";

/// The lines `commands` send for `target`, in order, or `None` when they can't
/// run: no command left, `{player}` without a player target, an unsafe or
/// missing name, or an `each` button without anyone (valid) online.
pub(super) fn custom_button_lines(
    commands: &[String],
    target: ToyboxButtonTarget,
    player: Option<&str>,
    players: Option<&[String]>,
) -> Option<Vec<String>> {
    let lines: Vec<String> = commands
        .iter()
        .filter_map(|command| custom_command(command))
        .collect();
    if lines.is_empty() {
        return None;
    }
    let for_player = |name: &str| -> Vec<String> {
        lines
            .iter()
            .map(|line| line.replace(PLAYER_PLACEHOLDER, name))
            .collect()
    };
    match target {
        ToyboxButtonTarget::None => {
            (!lines.iter().any(|line| line.contains(PLAYER_PLACEHOLDER))).then(|| lines.clone())
        }
        ToyboxButtonTarget::Player => player
            .filter(|name| is_valid_player_name(name))
            .map(for_player),
        ToyboxButtonTarget::Each => {
            let all: Vec<String> = players?
                .iter()
                .filter(|name| is_valid_player_name(name))
                .flat_map(|name| for_player(name))
                .collect();
            (!all.is_empty()).then_some(all)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// Shared with the frontend's tests (`src/lib/toybox/custom-buttons.test.ts`).
    const VECTORS: &str = include_str!("../../../../../src/lib/toybox/toybox-command-vectors.json");

    #[test]
    fn the_lines_match_the_shared_vectors() {
        let vectors: Value = serde_json::from_str(VECTORS).unwrap();
        let cases = vectors["customButtons"].as_array().unwrap();
        assert!(cases.len() > 8);
        for case in cases {
            let commands: Vec<String> = serde_json::from_value(case["commands"].clone()).unwrap();
            let target: ToyboxButtonTarget =
                serde_json::from_value(case["target"].clone()).unwrap();
            let players: Option<Vec<String>> =
                serde_json::from_value(case["players"].clone()).unwrap();
            let expected: Option<Vec<String>> =
                serde_json::from_value(case["lines"].clone()).unwrap();
            assert_eq!(
                custom_button_lines(
                    &commands,
                    target,
                    case["player"].as_str(),
                    players.as_deref(),
                ),
                expected,
                "{case}"
            );
        }
    }
}
