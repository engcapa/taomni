//! Shape of the readback; the Apple adapter supplies the actual retained
//! member identity. No endpoint or credentials are part of this contract.
pub(super) fn configuration_matches(
    proxied: bool,
    observed_count: Option<usize>,
    same_member: bool,
) -> bool {
    match (proxied, observed_count) {
        (false, Some(0)) => true,
        (true, Some(1)) => same_member,
        _ => false,
    }
}

/// WKWebsiteDataStore's change API provides no drain acknowledgment for the
/// existing connections. Preserve the original pages until Core confirms the
/// change; install a different route only before the next view is created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RouteUpdate {
    Keep,
    Review,
    Install,
}
pub(super) fn update(same_live_installation: bool, live_views: usize) -> RouteUpdate {
    if same_live_installation {
        RouteUpdate::Keep
    } else if live_views > 0 {
        RouteUpdate::Review
    } else {
        RouteUpdate::Install
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_streams_and_forms_are_not_silently_reconfigured_while_a_review_is_pending() {
        assert_eq!(update(true, 2), RouteUpdate::Keep);
        assert_eq!(update(false, 2), RouteUpdate::Review);
        assert_eq!(update(false, 1), RouteUpdate::Review);
        assert_eq!(update(false, 0), RouteUpdate::Install);
    }
    #[test]
    fn one_unrelated_proxy_is_not_evidence_for_the_selected_route() {
        assert!(configuration_matches(true, Some(1), true));
        assert!(!configuration_matches(true, Some(1), false));
        for n in [None, Some(0), Some(2)] {
            assert!(!configuration_matches(true, n, true));
        }
    }
    #[test]
    fn direct_mode_requires_a_known_empty_store_not_an_absent_readback() {
        assert!(configuration_matches(false, Some(0), false));
        for n in [None, Some(1), Some(2)] {
            assert!(!configuration_matches(false, n, true));
        }
    }
}
