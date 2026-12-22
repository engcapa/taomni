//! Runtime observations for the current physical browser context. Unknown
//! means no evidence: merely being linked to a web engine, blocking device
//! capture, or selecting a proxy never proves a process or transport policy.
use super::service::BrowserService;
use serde::Serialize;
#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Observed {
    pub process_sandbox: Option<bool>,
    pub tracking_prevention: Option<bool>,
    pub third_party_cookies: Option<&'static str>,
    pub web_rtc_disabled: Option<bool>,
    pub reputation_requested: Option<bool>,
    /// Only set after reaching the live, matching physical view. An adapter
    /// policy is not evidence of a particular OS dialog or gesture outcome.
    pub view_adapter: Option<&'static str>,
    pub media_requires_gesture: Option<bool>,
    pub element_fullscreen: Option<bool>,
    pub native_status_bar: Option<bool>,
    pub native_script_dialogs: Option<bool>,
    pub external_drop: Option<bool>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Report {
    #[serde(skip)]
    pub network_revision: u64,
    pub platform: &'static str,
    pub engine: Option<String>,
    pub engine_version: Option<String>,
    pub observations: Observed,
    pub safe_browsing: &'static str,
    pub system_permissions: &'static str,
    pub isolated: Option<bool>,
    pub route_state: &'static str,
    pub route_mode: Option<&'static str>,
    pub routes: Vec<String>,
    pub download_kinds: Vec<String>,
    pub limitations: Vec<super::model::CapabilityLimitation>,
}
pub(crate) fn version(s: &str) -> Option<String> {
    for prefix in ["WebView2 ", "WebKitGTK ", "WKWebView "] {
        if let Some(v) = s.strip_prefix(prefix) {
            let n = v.trim();
            if n.len() <= 64
                && n.split('.').count() >= 2
                && n.split('.')
                    .all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()))
            {
                return Some(n.into());
            }
        }
    }
    None
}
impl BrowserService {
    pub(crate) fn security_report(&self) -> Report {
        // Never marshal to a native UI thread while holding actor state.
        fn subject(i: &super::service::Inner) -> Option<(String, u64)> {
            let t = i
                .session
                .groups
                .iter()
                .find(|g| g.window_label == "main")?
                .active_tab()?;
            (t.view_ready && t.kind == super::model::TabKind::Web)
                .then(|| (t.id.clone(), t.view_epoch))
        }
        let (driver, view) = {
            let i = self.lock();
            (i.driver.clone(), subject(&i))
        };
        let sampled = driver
            .as_ref()
            .map(|d| d.security_observations(view.as_ref().map(|(t, e)| (t.as_str(), *e))))
            .unwrap_or_default();
        let i = self.lock();
        let driver = i.driver.as_ref().filter(|d| {
            driver
                .as_ref()
                .is_some_and(|original| std::sync::Arc::ptr_eq(original, d))
        });
        let observations = if driver.is_some() && subject(&i) == view {
            sampled
        } else {
            Default::default()
        };
        let caps = driver.map(|d| d.caps());
        let engine = caps.as_ref().and_then(|c| {
            (!c.engine.is_empty() && c.engine != "unattached").then(|| c.engine.clone())
        });
        let (route_state, route_mode) = match &i.route {
            super::service::RouteState::Ready(r) => ("ready", Some(r.mode.as_str())),
            super::service::RouteState::Pending => ("pending", None),
            super::service::RouteState::Failed(_) => ("blocked", None),
            _ => ("unknown", None),
        };
        Report {
            network_revision: i.network_version,
            route_state,
            route_mode,
            platform: std::env::consts::OS,
            engine_version: engine.as_deref().and_then(version),
            engine,
            safe_browsing: match observations.reputation_requested {
                Some(true) => "requested",
                Some(false) => "off",
                None => "system-unverified",
            },
            observations,
            system_permissions: "system-managed",
            isolated: caps.as_ref().map(|c| c.isolated),
            routes: caps.as_ref().map(|c| c.routes.clone()).unwrap_or_default(),
            download_kinds: caps
                .as_ref()
                .map(|c| c.download_kinds.clone())
                .unwrap_or_default(),
            limitations: caps.map(|c| c.limitations).unwrap_or_default(),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_measured_runtime_versions_are_named() {
        assert_eq!(version("WebKitGTK 2.52.1").as_deref(), Some("2.52.1"));
        assert_eq!(version("WebView2 131.0.2.3").as_deref(), Some("131.0.2.3"));
        assert_eq!(
            version("WKWebView 20621.1.15.11").as_deref(),
            Some("20621.1.15.11")
        );
        for s in [
            "unattached",
            "WKWebView (macOS 14.2)",
            "WebKitGTK unknown",
            "WebView2 1..2",
        ] {
            assert!(version(s).is_none())
        }
        assert!(Observed::default().web_rtc_disabled.is_none())
    }
}
