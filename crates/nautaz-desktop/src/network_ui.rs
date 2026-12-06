//! Spec 026: the «Red simulada» badge of a panel header. Shown only while the space has
//! active `route` rules under `policy.routes:"allow"`, so the person watching the window
//! knows the page may be answered by an agent and not by the server.

use crate::i18n::{Key, Locale, tr};
use nautaz_protocol::{RoutePolicy, RouteStatus};

/// Label and tooltip of the badge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkBadge {
    pub label: String,
    pub tooltip: String,
}

/// `None` (hidden) unless interception is allowed and at least one rule is still active.
pub fn badge(locale: Locale, routes: &RouteStatus) -> Option<NetworkBadge> {
    if routes.policy != RoutePolicy::Allow || routes.active == 0 {
        return None;
    }
    Some(NetworkBadge {
        label: tr(locale, Key::SimulatedNetwork).to_owned(),
        tooltip: tr(locale, Key::SimulatedNetworkTooltip)
            .replace("{rules}", &routes.active.to_string())
            .replace("{hits}", &routes.hits.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(policy: RoutePolicy, active: usize, hits: u64) -> RouteStatus {
        RouteStatus {
            policy,
            active,
            hits,
        }
    }

    #[test]
    fn s026_badge_only_while_rules_are_active() {
        assert_eq!(badge(Locale::Es, &status(RoutePolicy::Deny, 0, 0)), None);
        assert_eq!(badge(Locale::Es, &status(RoutePolicy::Allow, 0, 7)), None);
        let es = badge(Locale::Es, &status(RoutePolicy::Allow, 2, 5)).unwrap();
        assert_eq!(es.label, "Red simulada");
        assert!(es.tooltip.contains("2 reglas") && es.tooltip.contains("5 peticiones"));
        let en = badge(Locale::En, &status(RoutePolicy::Allow, 1, 0)).unwrap();
        assert_eq!(en.label, "Simulated network");
        assert!(!en.tooltip.contains('{'));
    }
}
