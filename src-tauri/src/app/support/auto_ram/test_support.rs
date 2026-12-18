//! A server footprint for the auto RAM tests.

use super::*;

pub(super) fn footprint(kind: ServerKind) -> ServerFootprint {
    ServerFootprint {
        kind,
        plugin_count: 0,
        mod_count: 0,
        max_players: Some(20),
    }
}
