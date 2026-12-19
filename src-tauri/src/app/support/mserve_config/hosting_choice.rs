//! mserve.json `hosting_choice`: how the user said others will reach the server
//! (the wizard's "How will others connect?" slide). Servers mserve didn't create
//! (imports, older files) have none, and toggling the tunnel or UPnP leaves them
//! without one. For the rest, the choice follows the user's later toggles, so a
//! "finish tunnel setup" prompt stops once they pick something else.

pub(in crate::app) const HOSTING_CHOICE_TUNNEL: &str = "tunnel";
pub(in crate::app) const HOSTING_CHOICE_PORT_FORWARD: &str = "port-forward";
pub(in crate::app) const HOSTING_CHOICE_LOCAL: &str = "local";

/// A known hosting choice, or `None` for a missing or unknown value.
pub(in crate::app) fn normalize_hosting_choice(raw: Option<&str>) -> Option<String> {
    match raw.map(str::trim) {
        Some(
            choice @ (HOSTING_CHOICE_TUNNEL | HOSTING_CHOICE_PORT_FORWARD | HOSTING_CHOICE_LOCAL),
        ) => Some(choice.to_string()),
        _ => None,
    }
}

/// The choice after the tunnel is turned on or off. Turning it on makes it the
/// choice; turning it off moves a tunnel choice to UPnP (when that is on) or to
/// local. Any other choice is kept, and a server without one stays without.
pub(in crate::app) fn hosting_choice_after_tunnel_toggle(
    current: Option<&str>,
    tunnel_enabled: bool,
    upnp_enabled: bool,
) -> Option<String> {
    let current = normalize_hosting_choice(current)?;
    let next = if tunnel_enabled {
        HOSTING_CHOICE_TUNNEL
    } else if current == HOSTING_CHOICE_TUNNEL {
        if upnp_enabled {
            HOSTING_CHOICE_PORT_FORWARD
        } else {
            HOSTING_CHOICE_LOCAL
        }
    } else {
        return Some(current);
    };
    Some(next.to_string())
}

/// The choice after UPnP is turned on or off. Turning it on makes port
/// forwarding the choice unless a tunnel is running alongside it. Turning it off
/// keeps the choice: a manual router forward still counts as port forwarding.
pub(in crate::app) fn hosting_choice_after_upnp_toggle(
    current: Option<&str>,
    upnp_enabled: bool,
    tunnel_enabled: bool,
) -> Option<String> {
    let current = normalize_hosting_choice(current)?;
    if upnp_enabled && !tunnel_enabled {
        return Some(HOSTING_CHOICE_PORT_FORWARD.to_string());
    }
    Some(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_keeps_only_known_choices() {
        assert_eq!(
            normalize_hosting_choice(Some(" tunnel ")).as_deref(),
            Some("tunnel")
        );
        assert_eq!(
            normalize_hosting_choice(Some("port-forward")).as_deref(),
            Some("port-forward")
        );
        assert_eq!(
            normalize_hosting_choice(Some("local")).as_deref(),
            Some("local")
        );
        assert_eq!(normalize_hosting_choice(Some("lan")), None);
        assert_eq!(normalize_hosting_choice(Some("")), None);
        assert_eq!(normalize_hosting_choice(None), None);
    }

    #[test]
    fn a_server_without_a_choice_never_gets_one() {
        assert_eq!(hosting_choice_after_tunnel_toggle(None, true, false), None);
        assert_eq!(hosting_choice_after_tunnel_toggle(None, false, true), None);
        assert_eq!(hosting_choice_after_upnp_toggle(None, true, false), None);
    }

    #[test]
    fn tunnel_toggles_move_the_choice() {
        assert_eq!(
            hosting_choice_after_tunnel_toggle(Some("local"), true, false).as_deref(),
            Some("tunnel")
        );
        assert_eq!(
            hosting_choice_after_tunnel_toggle(Some("tunnel"), false, false).as_deref(),
            Some("local")
        );
        assert_eq!(
            hosting_choice_after_tunnel_toggle(Some("tunnel"), false, true).as_deref(),
            Some("port-forward")
        );
        // Turning off a tunnel that wasn't the choice keeps the choice.
        assert_eq!(
            hosting_choice_after_tunnel_toggle(Some("port-forward"), false, false).as_deref(),
            Some("port-forward")
        );
    }

    #[test]
    fn upnp_on_replaces_a_pending_tunnel_choice() {
        assert_eq!(
            hosting_choice_after_upnp_toggle(Some("tunnel"), true, false).as_deref(),
            Some("port-forward")
        );
        assert_eq!(
            hosting_choice_after_upnp_toggle(Some("local"), true, false).as_deref(),
            Some("port-forward")
        );
        // A running tunnel stays the choice; UPnP is extra.
        assert_eq!(
            hosting_choice_after_upnp_toggle(Some("tunnel"), true, true).as_deref(),
            Some("tunnel")
        );
        // UPnP off keeps a manual port forward.
        assert_eq!(
            hosting_choice_after_upnp_toggle(Some("port-forward"), false, false).as_deref(),
            Some("port-forward")
        );
    }
}
