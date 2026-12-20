//! Custom buttons (`custom_buttons` in `.mserve-toybox.json`): the user's own
//! Toybox buttons, each a name, a color, one or more console commands run in
//! order, a target and an optional confirm. The app runs them (and pins them
//! to the Overview as `custom:<id>`); the scheduler runs one for a schedule
//! or a countdown's end (`toybox_scheduler/buttons.rs`).
//!
//! The list is stored like the scheduler's lists (`schedules.rs`): each entry
//! is read on its own, one this build can't read is kept and not shown, and
//! fields a newer mserve added survive an edit.

use super::schedules::{TEXT_COLORS, check_command_len, default_color, is_valid_id};
use serde::{Deserialize, Serialize};

/// `custom:` + the id must fit a pin id (at most 64 characters).
const CUSTOM_BUTTON_PIN_PREFIX: &str = "custom:";
const MAX_BUTTON_ID_LEN: usize = 64 - CUSTOM_BUTTON_PIN_PREFIX.len();
const MAX_BUTTON_NAME_LEN: usize = 64;
/// The most commands one button runs.
const MAX_BUTTON_COMMANDS: usize = 10;

/// Who a button's commands are for. `{player}` in them becomes the name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(in crate::app) enum ToyboxButtonTarget {
    /// The commands as they are.
    #[default]
    None,
    /// A player picked in the app (a schedule can't run these).
    Player,
    /// Every online player in turn.
    Each,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::app) struct ToyboxCustomButton {
    pub id: String,
    pub name: String,
    /// One of the text colors.
    #[serde(default = "default_color")]
    pub color: String,
    /// Console commands, as typed. A blank one is skipped when the button runs.
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(default)]
    pub target: ToyboxButtonTarget,
    /// The app asks before it runs the button.
    #[serde(default)]
    pub confirm: bool,
}

/// A line break would end the command and start another one.
fn has_line_break(command: &str) -> bool {
    command.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
}

pub(super) fn check_custom_button(button: &ToyboxCustomButton) -> Result<(), String> {
    if !is_valid_id(&button.id) || button.id.len() > MAX_BUTTON_ID_LEN {
        return Err(format!("\"{}\" is not a valid button id.", button.id));
    }
    if button.name.chars().count() > MAX_BUTTON_NAME_LEN {
        return Err(format!(
            "A button name can be at most {MAX_BUTTON_NAME_LEN} characters."
        ));
    }
    if !TEXT_COLORS.contains(&button.color.as_str()) {
        return Err(format!("\"{}\" is not a text color.", button.color));
    }
    if button.commands.len() > MAX_BUTTON_COMMANDS {
        return Err(format!(
            "A button runs at most {MAX_BUTTON_COMMANDS} commands."
        ));
    }
    for command in &button.commands {
        if has_line_break(command) {
            return Err(
                "A command can't have a line break: add it as another command.".to_string(),
            );
        }
        check_command_len(command)?;
    }
    Ok(())
}
