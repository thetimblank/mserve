//! mserve.json `whitelist_join_prompt`: what the players panel does when a
//! player who isn't whitelisted tries to join. The frontend reads it (the
//! prompt is built from the live console lines); the backend only stores it.
//! It saves live through `set_server_whitelist_join_prompt`, never staged.

/// The prompt stays until the user adds or dismisses the player (the default).
pub(in crate::app) const WHITELIST_JOIN_PROMPT_UNTIL_HANDLED: &str = "until-handled";

/// Every value mserve.json may hold, the default first.
const WHITELIST_JOIN_PROMPT_MODES: [&str; 3] =
    [WHITELIST_JOIN_PROMPT_UNTIL_HANDLED, "auto-hide", "off"];

/// A known mode as written, else the default (a missing key, junk, another case).
pub(in crate::app) fn normalize_whitelist_join_prompt(raw: Option<&str>) -> String {
    raw.map(str::trim)
        .and_then(|value| {
            WHITELIST_JOIN_PROMPT_MODES
                .iter()
                .find(|mode| mode.eq_ignore_ascii_case(value))
        })
        .copied()
        .unwrap_or(WHITELIST_JOIN_PROMPT_UNTIL_HANDLED)
        .to_string()
}

/// The mode to save, or an error for a value mserve doesn't know.
pub(in crate::app) fn parse_whitelist_join_prompt(raw: &str) -> Result<&'static str, String> {
    let value = raw.trim();
    WHITELIST_JOIN_PROMPT_MODES
        .iter()
        .find(|mode| mode.eq_ignore_ascii_case(value))
        .copied()
        .ok_or_else(|| format!("Unknown whitelist prompt setting: {value}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_keeps_known_modes_and_defaults_the_rest() {
        assert_eq!(normalize_whitelist_join_prompt(None), "until-handled");
        assert_eq!(normalize_whitelist_join_prompt(Some("off")), "off");
        assert_eq!(
            normalize_whitelist_join_prompt(Some(" Auto-Hide ")),
            "auto-hide"
        );
        assert_eq!(
            normalize_whitelist_join_prompt(Some("sometimes")),
            "until-handled"
        );
        assert_eq!(normalize_whitelist_join_prompt(Some("")), "until-handled");
    }

    #[test]
    fn only_known_modes_can_be_saved() {
        assert_eq!(parse_whitelist_join_prompt("auto-hide"), Ok("auto-hide"));
        assert_eq!(parse_whitelist_join_prompt("OFF"), Ok("off"));
        assert!(parse_whitelist_join_prompt("never").is_err());
    }
}
