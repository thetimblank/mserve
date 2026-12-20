//! The Fun events a schedule's "random fun event" runs: fireworks, a
//! lightning storm, a mob drop, a launch and a random teleport. The app's
//! Fun section runs the same events with `src/lib/toybox/fun.ts`; both are
//! tested against the shared vectors in
//! `src/lib/toybox/toybox-command-vectors.json`, so a change here needs the
//! same change there (see that file's doc for why each command looks the way
//! it does).
//!
//! Every event uses the 1.13+ syntax (`execute at`, `effect give`, flattened
//! entity ids), so nothing runs on an older server. A firework rocket's item
//! is written as data components from 1.20.5 and as an NBT `tag` before.

use super::text::{meets_patch_version, meets_version};
use crate::app::support::{FUN_EVENTS, is_valid_player_name};
use rand::Rng;

/// Every Fun event needs the 1.13 syntax.
pub(super) const FUN_VERSION: (u32, u32) = (1, 13);
/// Items became data components in 1.20.5.
const FIREWORK_COMPONENTS_VERSION: (u32, u32, u32) = (1, 20, 5);
/// Passive mobs every 1.13+ server has.
pub(super) const FUN_MOBS: [&str; 7] = [
    "chicken", "pig", "sheep", "cow", "rabbit", "parrot", "turtle",
];
const RANDOM_TELEPORT_RANGES: [&str; 3] = ["100", "500", "2000"];
/// The range a random fun event's teleport uses.
const DEFAULT_RANDOM_TELEPORT_RANGE: &str = "500";
const SPREAD_DISTANCE: u32 = 10;
const EVERYONE: &str = "@a";

/// Where the rockets start around each player, and their colors.
const ROCKETS: [(&str, u32); 3] = [
    ("~2 ~2 ~", 0xff5555),
    ("~-2 ~2 ~", 0xffaa00),
    ("~ ~2 ~2", 0x55ffff),
];
/// Ticks before a rocket bursts: high enough that its blast misses the player.
const ROCKET_LIFETIME: u32 = 30;
const LIGHTNING_OFFSETS: [&str; 4] = ["~6 ~ ~6", "~-6 ~ ~6", "~6 ~ ~-6", "~-6 ~ ~-6"];
const MOB_OFFSETS: [&str; 3] = ["~1 ~5 ~", "~-1 ~5 ~", "~ ~5 ~1"];

/// The options an event takes (a mob drop's mob, a teleport's range).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct FunOptions<'a> {
    pub mob: Option<&'a str>,
    pub range: Option<&'a str>,
}

/// `@a`, or the player when the name is valid.
fn target(player: Option<&str>) -> Option<&str> {
    match player {
        None => Some(EVERYONE),
        Some(name) if is_valid_player_name(name) => Some(name),
        Some(_) => None,
    }
}

fn firework_item(color: u32, version: Option<&str>) -> String {
    if meets_patch_version(version, FIREWORK_COMPONENTS_VERSION) {
        format!(
            r#"{{id:"minecraft:firework_rocket",count:1,components:{{"minecraft:fireworks":{{flight_duration:1,explosions:[{{shape:"large_ball",colors:[I;{color}],has_trail:true,has_twinkle:true}}]}}}}}}"#
        )
    } else {
        format!(
            r#"{{id:"minecraft:firework_rocket",Count:1b,tag:{{Fireworks:{{Flight:1b,Explosions:[{{Type:1b,Colors:[I;{color}],Trail:1b,Flicker:1b}}]}}}}}}"#
        )
    }
}

/// The commands of one Fun event, or `None` on a server older than 1.13, for
/// an unknown event or option, or an unsafe name.
pub(super) fn fun_event_commands(
    event: &str,
    options: FunOptions,
    version: Option<&str>,
    player: Option<&str>,
) -> Option<Vec<String>> {
    if !meets_version(version, FUN_VERSION) {
        return None;
    }
    let target = target(player)?;
    match event {
        "fireworks" => Some(
            ROCKETS
                .iter()
                .map(|(offset, color)| {
                    format!(
                        "execute at {target} run summon firework_rocket {offset} {{LifeTime:{ROCKET_LIFETIME},FireworksItem:{}}}",
                        firework_item(*color, version)
                    )
                })
                .collect(),
        ),
        "lightning-storm" => Some(
            LIGHTNING_OFFSETS
                .iter()
                .map(|offset| format!("execute at {target} run summon lightning_bolt {offset}"))
                .collect(),
        ),
        "mob-drop" => {
            let mob = options.mob.filter(|mob| FUN_MOBS.contains(mob))?;
            Some(
                MOB_OFFSETS
                    .iter()
                    .map(|offset| format!("execute at {target} run summon {mob} {offset}"))
                    .collect(),
            )
        }
        "launch" => Some(vec![
            format!("effect give {target} levitation 1 10 true"),
            format!("effect give {target} slow_falling 8 0 true"),
        ]),
        "random-teleport" => {
            let range = options
                .range
                .filter(|range| RANDOM_TELEPORT_RANGES.contains(range))?;
            Some(vec![format!(
                "spreadplayers ~ ~ {SPREAD_DISTANCE} {range} false {EVERYONE}"
            )])
        }
        _ => None,
    }
}

/// How the console note names an event.
fn fun_event_label(event: &str) -> &'static str {
    match event {
        "fireworks" => "Fireworks",
        "lightning-storm" => "Lightning storm",
        "mob-drop" => "Mob drop",
        "launch" => "Launch",
        "random-teleport" => "Random teleport",
        _ => "Fun event",
    }
}

/// The event a random fun event ran, and its commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FunPick {
    pub label: &'static str,
    pub commands: Vec<String>,
}

/// Picks one of `events` (the ones this build knows; each counted once) and
/// builds it for everyone online: a mob drop's mob is picked at random too,
/// and a teleport uses the default range. `None` when nothing can run (no
/// known event, or a server older than 1.13).
pub(super) fn pick_random_fun_event(
    events: &[String],
    version: Option<&str>,
    rng: &mut impl Rng,
) -> Option<FunPick> {
    if !meets_version(version, FUN_VERSION) {
        return None;
    }
    let mut candidates: Vec<&str> = Vec::new();
    for event in events {
        if FUN_EVENTS.contains(&event.as_str()) && !candidates.contains(&event.as_str()) {
            candidates.push(event);
        }
    }
    if candidates.is_empty() {
        return None;
    }
    let event = candidates[rng.gen_range(0..candidates.len())];
    let mob = FUN_MOBS[rng.gen_range(0..FUN_MOBS.len())];
    let options = FunOptions {
        mob: Some(mob),
        range: Some(DEFAULT_RANDOM_TELEPORT_RANGE),
    };
    Some(FunPick {
        label: fun_event_label(event),
        commands: fun_event_commands(event, options, version, None)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;
    use rand::rngs::mock::StepRng;
    use serde_json::Value;
    use std::collections::HashSet;

    /// Shared with the frontend's tests (`src/lib/toybox/fun.test.ts`).
    const VECTORS: &str = include_str!("../../../../../src/lib/toybox/toybox-command-vectors.json");

    #[test]
    fn the_builders_match_the_shared_vectors() {
        let vectors: Value = serde_json::from_str(VECTORS).unwrap();
        let cases = vectors["fun"].as_array().unwrap();
        assert!(cases.len() > 10);
        for case in cases {
            let options = FunOptions {
                mob: case["options"]["mob"].as_str(),
                range: case["options"]["range"].as_str(),
            };
            let expected: Option<Vec<String>> =
                serde_json::from_value(case["commands"].clone()).unwrap();
            assert_eq!(
                fun_event_commands(
                    case["event"].as_str().unwrap(),
                    options,
                    case["version"].as_str(),
                    case["player"].as_str(),
                ),
                expected,
                "{case}"
            );
        }
    }

    #[test]
    fn every_fun_event_has_a_builder() {
        for event in FUN_EVENTS {
            let options = FunOptions {
                mob: Some("pig"),
                range: Some("100"),
            };
            assert!(
                fun_event_commands(event, options, Some("1.21.4"), None).is_some(),
                "{event}"
            );
            assert_ne!(fun_event_label(event), "Fun event");
        }
    }

    #[test]
    fn a_random_event_is_one_of_the_enabled_ones() {
        let events = vec!["launch".to_string(), "fireworks".to_string()];
        let mut rng = StdRng::seed_from_u64(7);
        let mut seen = HashSet::new();
        for _ in 0..200 {
            let pick = pick_random_fun_event(&events, Some("1.21.4"), &mut rng).unwrap();
            assert!(["Launch", "Fireworks"].contains(&pick.label), "{pick:?}");
            seen.insert(pick.label);
        }
        // Both come up.
        assert_eq!(seen.len(), 2);
    }

    #[test]
    fn the_rng_decides_the_event_and_the_mob() {
        let events = vec!["mob-drop".to_string()];
        // StepRng(0, 0) always picks the first: the first mob.
        let pick = pick_random_fun_event(&events, None, &mut StepRng::new(0, 0)).unwrap();
        assert_eq!(pick.label, "Mob drop");
        assert_eq!(pick.commands[0], "execute at @a run summon chicken ~1 ~5 ~");
        // The order of the list decides, not a fixed preference.
        let events = vec!["random-teleport".to_string(), "fireworks".to_string()];
        let pick = pick_random_fun_event(&events, None, &mut StepRng::new(0, 0)).unwrap();
        assert_eq!(
            pick.commands,
            vec!["spreadplayers ~ ~ 10 500 false @a".to_string()]
        );
    }

    #[test]
    fn nothing_runs_without_a_known_event_or_on_an_old_server() {
        let mut rng = StdRng::seed_from_u64(1);
        assert_eq!(
            pick_random_fun_event(&["confetti".to_string()], None, &mut rng),
            None
        );
        assert_eq!(pick_random_fun_event(&[], None, &mut rng), None);
        assert_eq!(
            pick_random_fun_event(&["fireworks".to_string()], Some("1.12.2"), &mut rng),
            None
        );
        // An unknown event next to a known one is skipped, not picked.
        for _ in 0..50 {
            let pick = pick_random_fun_event(
                &["confetti".to_string(), "launch".to_string()],
                None,
                &mut rng,
            )
            .unwrap();
            assert_eq!(pick.label, "Launch");
        }
    }
}
