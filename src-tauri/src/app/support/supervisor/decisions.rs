//! The pure lifecycle decisions: the next state, what an exit means, when to sleep.

use crate::app::LifecycleState;
use std::time::Duration;

/// Pure decision: which terminal state an owned child's exit lands in. A stop we
/// asked for (or a clean exit) is `Offline`; an idle-sleep stop parks in
/// `Sleeping`; anything else is a `Crashed`.
pub(super) fn terminal_state(
    requested: bool,
    sleep_requested: bool,
    exit_code: Option<i32>,
) -> LifecycleState {
    if sleep_requested {
        LifecycleState::Sleeping
    } else if requested || exit_code == Some(0) {
        LifecycleState::Offline
    } else {
        LifecycleState::Crashed
    }
}

/// Pure decision: does an exit earn the on-close backup? A boot failure has
/// nothing new to save, and a force-kill (by the user or the stop-limit
/// escalation) cut the save off, whether the exit ends the runtime or parks it
/// in sleep.
pub(super) fn backs_up_on_close(ever_online: bool, force_killed: bool) -> bool {
    ever_online && !force_killed
}

/// Pure decision: should this poll cycle put the server to sleep? Only an owned,
/// non-proxy, online server with sleep enabled and a confirmed empty player count
/// that has stayed empty at least `threshold` qualifies. A `None` player reading
/// (SLP failed) is treated as "unknown", never "empty", so we never sleep a
/// server we can't prove is idle — the caller resets the idle clock on `None`.
pub(super) fn should_sleep(
    state: LifecycleState,
    has_child: bool,
    is_proxy: bool,
    sleep_enabled: bool,
    players_online: Option<u32>,
    idle_for: Duration,
    threshold: Duration,
) -> bool {
    matches!(state, LifecycleState::Online)
        && has_child
        && !is_proxy
        && sleep_enabled
        && players_online == Some(0)
        && idle_for >= threshold
}

/// Pure decision: is the port still answered by what held it before the server
/// launched? The server can only take the port once those let go of it, so any
/// new listener is the server.
pub(super) fn answered_by_port_holder(holders: &[u32], listening: &[u32]) -> bool {
    listening.iter().all(|pid| holders.contains(pid))
}

/// Consecutive failed probes before an adopted (external) server is declared off.
pub(super) const EXTERNAL_OFFLINE_STREAK: u32 = 3;

/// Outcome of deciding the next lifecycle state for one poll cycle.
pub(super) struct StateDecision {
    pub(super) state: LifecycleState,
    /// The running streak of failed probes for an adopted server (0 once it is
    /// confirmed up by either an owned child or an accepting port).
    pub(super) miss_streak: u32,
    /// True when an adopted server has missed enough probes to be declared off,
    /// at which point the supervisor should exit.
    pub(super) external_terminal: bool,
}

/// Pure lifecycle transition for one poll cycle. Given the previous state,
/// whether we own the child process, whether the port is accepting, and the
/// running streak of failed probes for an adopted server, decide the next state.
///
/// Extracted from the supervisor loop so every transition is unit-testable
/// without spawning threads or sockets. The supervisor loop is a thin driver
/// around this function plus I/O.
pub(super) fn next_state(
    prev: LifecycleState,
    has_child: bool,
    accepting: bool,
    external_miss_streak: u32,
) -> StateDecision {
    if has_child {
        // We own the process, so up/down comes from the child, not the port.
        // The only port-driven transition is starting -> online once it binds.
        let state = match prev {
            LifecycleState::Starting if accepting => LifecycleState::Online,
            other => other,
        };
        StateDecision {
            state,
            miss_streak: 0,
            external_terminal: false,
        }
    } else if accepting {
        // No owned child but the port answers: an externally-started server. A
        // stop we sent it over RCON stays `stopping` until the port goes quiet.
        let state = match prev {
            LifecycleState::Stopping => LifecycleState::Stopping,
            _ => LifecycleState::RunningExternal,
        };
        StateDecision {
            state,
            miss_streak: 0,
            external_terminal: false,
        }
    } else {
        // Adopted server not answering: count the miss and give up after a streak.
        let miss_streak = external_miss_streak + 1;
        if miss_streak >= EXTERNAL_OFFLINE_STREAK {
            StateDecision {
                state: LifecycleState::Offline,
                miss_streak,
                external_terminal: true,
            }
        } else {
            StateDecision {
                state: prev,
                miss_streak,
                external_terminal: false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owned_starting_goes_online_when_port_accepts() {
        let d = next_state(LifecycleState::Starting, true, true, 0);
        assert_eq!(d.state, LifecycleState::Online);
        assert_eq!(d.miss_streak, 0);
        assert!(!d.external_terminal);
    }

    #[test]
    fn only_a_new_listener_on_a_held_port_is_the_server() {
        // BUG-074
        assert!(answered_by_port_holder(&[77], &[77]));
        assert!(!answered_by_port_holder(&[77], &[4321]));
        // Both at once: they listen on different addresses.
        assert!(!answered_by_port_holder(&[77], &[77, 4321]));
        // Another user's process can't be looked up; the server's can.
        assert!(answered_by_port_holder(&[], &[]));
        assert!(!answered_by_port_holder(&[], &[4321]));
    }

    #[test]
    fn owned_starting_stays_starting_until_port_accepts() {
        let d = next_state(LifecycleState::Starting, true, false, 0);
        assert_eq!(d.state, LifecycleState::Starting);
        assert!(!d.external_terminal);
    }

    #[test]
    fn owned_online_stays_online_even_if_probe_misses() {
        // With an owned child, up/down is the child's job, not the port probe — a
        // transient probe miss must not knock a running server offline.
        let d = next_state(LifecycleState::Online, true, false, 0);
        assert_eq!(d.state, LifecycleState::Online);
        assert!(!d.external_terminal);
    }

    #[test]
    fn no_child_accepting_is_adopted_as_external() {
        let d = next_state(LifecycleState::Offline, false, true, 2);
        assert_eq!(d.state, LifecycleState::RunningExternal);
        // A successful probe resets the miss streak.
        assert_eq!(d.miss_streak, 0);
        assert!(!d.external_terminal);
    }

    #[test]
    fn adopted_server_keeps_stopping_while_port_still_accepts() {
        // Regression: an RCON stop of an adopted server used to flip back
        // to running-external on the next poll.
        let d = next_state(LifecycleState::Stopping, false, true, 0);
        assert_eq!(d.state, LifecycleState::Stopping);
        assert!(!d.external_terminal);
    }

    #[test]
    fn adopted_stopping_goes_offline_after_streak() {
        let d = next_state(
            LifecycleState::Stopping,
            false,
            false,
            EXTERNAL_OFFLINE_STREAK - 1,
        );
        assert_eq!(d.state, LifecycleState::Offline);
        assert!(d.external_terminal);
    }

    #[test]
    fn external_miss_streak_counts_up_without_giving_up_early() {
        let d = next_state(LifecycleState::RunningExternal, false, false, 0);
        assert_eq!(d.state, LifecycleState::RunningExternal);
        assert_eq!(d.miss_streak, 1);
        assert!(!d.external_terminal);
    }

    #[test]
    fn external_goes_offline_and_terminal_after_streak() {
        // EXTERNAL_OFFLINE_STREAK consecutive misses declares the adopted server
        // off and signals the supervisor to exit.
        let d = next_state(
            LifecycleState::RunningExternal,
            false,
            false,
            EXTERNAL_OFFLINE_STREAK - 1,
        );
        assert_eq!(d.state, LifecycleState::Offline);
        assert_eq!(d.miss_streak, EXTERNAL_OFFLINE_STREAK);
        assert!(d.external_terminal);
    }

    #[test]
    fn terminal_state_requested_stop_is_offline() {
        assert_eq!(
            terminal_state(true, false, Some(0)),
            LifecycleState::Offline
        );
        assert_eq!(
            terminal_state(true, false, Some(130)),
            LifecycleState::Offline
        );
    }

    #[test]
    fn terminal_state_clean_exit_is_offline_even_if_unrequested() {
        assert_eq!(
            terminal_state(false, false, Some(0)),
            LifecycleState::Offline
        );
    }

    #[test]
    fn terminal_state_unrequested_nonzero_is_crashed() {
        assert_eq!(
            terminal_state(false, false, Some(1)),
            LifecycleState::Crashed
        );
        assert_eq!(terminal_state(false, false, None), LifecycleState::Crashed);
    }

    #[test]
    fn terminal_state_sleep_request_wins() {
        // An idle-sleep stop parks in Sleeping regardless of exit code.
        assert_eq!(
            terminal_state(true, true, Some(0)),
            LifecycleState::Sleeping
        );
        assert_eq!(
            terminal_state(true, true, Some(1)),
            LifecycleState::Sleeping
        );
        assert_eq!(terminal_state(false, true, None), LifecycleState::Sleeping);
    }

    const MIN: Duration = Duration::from_secs(60);

    #[test]
    fn should_sleep_when_idle_long_enough_and_empty() {
        assert!(should_sleep(
            LifecycleState::Online,
            true,
            false,
            true,
            Some(0),
            15 * MIN,
            15 * MIN,
        ));
    }

    #[test]
    fn should_not_sleep_before_threshold() {
        assert!(!should_sleep(
            LifecycleState::Online,
            true,
            false,
            true,
            Some(0),
            14 * MIN,
            15 * MIN,
        ));
    }

    #[test]
    fn should_not_sleep_with_players_or_unknown_count() {
        // Players online.
        assert!(!should_sleep(
            LifecycleState::Online,
            true,
            false,
            true,
            Some(2),
            30 * MIN,
            15 * MIN,
        ));
        // Unknown (SLP failed) — never sleep on an unproven-idle server.
        assert!(!should_sleep(
            LifecycleState::Online,
            true,
            false,
            true,
            None,
            30 * MIN,
            15 * MIN,
        ));
    }

    #[test]
    fn should_not_sleep_when_disabled_proxy_external_or_not_online() {
        // Disabled.
        assert!(!should_sleep(
            LifecycleState::Online,
            true,
            false,
            false,
            Some(0),
            30 * MIN,
            15 * MIN,
        ));
        // Proxy.
        assert!(!should_sleep(
            LifecycleState::Online,
            true,
            true,
            true,
            Some(0),
            30 * MIN,
            15 * MIN,
        ));
        // No owned child (adopted/external).
        assert!(!should_sleep(
            LifecycleState::RunningExternal,
            false,
            false,
            true,
            Some(0),
            30 * MIN,
            15 * MIN,
        ));
        // Not online yet.
        assert!(!should_sleep(
            LifecycleState::Starting,
            true,
            false,
            true,
            Some(0),
            30 * MIN,
            15 * MIN,
        ));
    }
}
