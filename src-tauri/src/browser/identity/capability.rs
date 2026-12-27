//! Capability state projection derived from the existing `Caps` and
//! `limitations` (DEC-01). Capabilities never report `available` until the
//! platform data actually confirms them; missing data stays `unknown`.

use super::super::model::{CapabilityLimitation, Caps};
use super::types::{CapabilityState, CapabilityStatus};
use serde_json::json;

fn limitation_for<'a>(caps: &'a Caps, names: &[&str]) -> Option<&'a CapabilityLimitation> {
    caps.limitations.iter().find(|limitation| {
        names
            .iter()
            .any(|name| limitation.capability.eq_ignore_ascii_case(name))
    })
}

fn status_from_limitation(limitation: &CapabilityLimitation) -> CapabilityStatus {
    match limitation.code.to_ascii_uppercase().as_str() {
        "UNAVAILABLE" | "UNSUPPORTED" => CapabilityStatus::Unavailable,
        "LIMITED" | "DEGRADED" => CapabilityStatus::Limited,
        _ => CapabilityStatus::Limited,
    }
}

fn state_with_limitation(
    capability: &str,
    confirmed: Option<bool>,
    effective_value: Option<serde_json::Value>,
    limitation_names: &[&str],
    caps: &Caps,
    requires_rebuild: bool,
) -> CapabilityState {
    let limitation = limitation_for(caps, limitation_names);
    let state = match (confirmed, limitation) {
        (Some(true), None) => CapabilityStatus::Available,
        (Some(true), Some(limitation))
            if limitation.code.eq_ignore_ascii_case("DEGRADED")
                || limitation.code.eq_ignore_ascii_case("LIMITED") =>
        {
            CapabilityStatus::Limited
        }
        (Some(true), Some(_)) => CapabilityStatus::Limited,
        (Some(false), Some(limitation)) => status_from_limitation(limitation),
        (Some(false), None) => CapabilityStatus::Unavailable,
        (None, Some(limitation)) => status_from_limitation(limitation),
        (None, None) => CapabilityStatus::Unknown,
    };
    CapabilityState {
        capability: capability.to_string(),
        state,
        detail_id: limitation.map(|item| item.detail_id.clone()),
        effective_value,
        requires_rebuild,
    }
}

/// Derive extended capability states from the existing capability projection.
pub fn derive_capability_states(caps: &Caps) -> Vec<CapabilityState> {
    let mut states = Vec::with_capacity(8 + caps.limitations.len());
    states.push(state_with_limitation(
        "engine",
        if caps.engine.trim().is_empty() {
            None
        } else {
            Some(true)
        },
        if caps.engine.trim().is_empty() {
            None
        } else {
            Some(json!(caps.engine))
        },
        &["engine", "web-view-driver"],
        caps,
        false,
    ));
    states.push(state_with_limitation(
        "isolated",
        Some(caps.isolated),
        Some(json!(caps.isolated)),
        &["isolated"],
        caps,
        true,
    ));
    states.push(state_with_limitation(
        "routes",
        Some(!caps.routes.is_empty()),
        Some(json!(caps.routes)),
        &["routes", "proxy-routes"],
        caps,
        true,
    ));
    states.push(state_with_limitation(
        "persistentSites",
        Some(caps.persistent_sites),
        Some(json!(caps.persistent_sites)),
        &["persistentSites", "persistent-sites"],
        caps,
        false,
    ));
    states.push(state_with_limitation(
        "liveMove",
        Some(caps.live_move),
        Some(json!(caps.live_move)),
        &["liveMove", "live-move"],
        caps,
        false,
    ));
    states.push(state_with_limitation(
        "find",
        Some(caps.find),
        Some(json!(caps.find)),
        &["find", "find-count"],
        caps,
        false,
    ));
    states.push(state_with_limitation(
        "downloads",
        Some(!caps.download_kinds.is_empty()),
        Some(json!(caps.download_kinds)),
        &["downloads", "download"],
        caps,
        false,
    ));

    for limitation in &caps.limitations {
        let already_projected = states.iter().any(|state| {
            state
                .capability
                .eq_ignore_ascii_case(&limitation.capability)
                || state
                    .detail_id
                    .as_deref()
                    .is_some_and(|detail| detail == limitation.detail_id)
        });
        if already_projected {
            continue;
        }
        states.push(CapabilityState {
            capability: limitation.capability.clone(),
            state: status_from_limitation(limitation),
            detail_id: Some(limitation.detail_id.clone()),
            effective_value: None,
            requires_rebuild: matches!(
                limitation.capability.as_str(),
                "proxy-routes" | "proxy-auth"
            ),
        });
    }
    states
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::model::CapabilityLimitation;

    #[test]
    fn limited_caps_report_unavailable_and_never_fake_available() {
        let caps = Caps::limited("none", "engine-not-initialized");
        let states = derive_capability_states(&caps);
        let isolated = states
            .iter()
            .find(|state| state.capability == "isolated")
            .unwrap();
        assert_eq!(isolated.state, CapabilityStatus::Unavailable);
        assert_eq!(
            isolated.detail_id.as_deref(),
            Some("engine-not-initialized")
        );
        assert!(isolated.requires_rebuild);
        let engine = states
            .iter()
            .find(|state| state.capability == "engine")
            .unwrap();
        assert_eq!(engine.effective_value, Some(json!("none")));
        let routes = states
            .iter()
            .find(|state| state.capability == "routes")
            .unwrap();
        assert_ne!(routes.state, CapabilityStatus::Available);
    }

    #[test]
    fn full_caps_project_each_capability_with_effective_values() {
        let caps = Caps::linux_webkit("WebKitGTK");
        let states = derive_capability_states(&caps);
        let find = states
            .iter()
            .find(|state| state.capability == "find")
            .unwrap();
        assert_eq!(find.state, CapabilityStatus::Available);
        assert_eq!(find.effective_value, Some(json!(true)));
        let downloads = states
            .iter()
            .find(|state| state.capability == "downloads")
            .unwrap();
        assert_eq!(
            downloads.effective_value,
            Some(json!(["managed-get", "native-response"]))
        );
        let persistent = states
            .iter()
            .find(|state| state.capability == "persistentSites")
            .unwrap();
        assert_eq!(persistent.state, CapabilityStatus::Available);
    }

    #[test]
    fn extra_limitations_and_degraded_capabilities_stay_visible() {
        let mut caps = Caps::linux_webkit("WebKitGTK");
        caps.persistent_sites = false;
        caps.limitations.push(CapabilityLimitation {
            capability: "persistent-sites".into(),
            code: "DEGRADED".into(),
            detail_id: "cookie-store-limited".into(),
        });
        caps.limitations.push(CapabilityLimitation {
            capability: "popup-opener".into(),
            code: "UNSUPPORTED".into(),
            detail_id: "new-window-opener-blocked".into(),
        });
        let states = derive_capability_states(&caps);
        let persistent = states
            .iter()
            .find(|state| state.capability == "persistentSites")
            .unwrap();
        assert_eq!(persistent.state, CapabilityStatus::Limited);
        assert_eq!(
            persistent.detail_id.as_deref(),
            Some("cookie-store-limited")
        );
        let popup = states
            .iter()
            .find(|state| state.capability == "popup-opener")
            .unwrap();
        assert_eq!(popup.state, CapabilityStatus::Unavailable);
        assert_eq!(
            popup.detail_id.as_deref(),
            Some("new-window-opener-blocked")
        );
    }
}
