//! Source indicators describe the committed native document, never a typed or
//! merely pending address. Inspecting them makes no network request.
use super::{
    model::*,
    service::{BrowserService, Inner, RouteState},
    session_ops::validate_lease,
};
use serde::Serialize;
use url::Url;
#[cfg(test)]
mod tests;
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CertificateFacts {
    pub status: &'static str,
    pub subject: Option<String>,
    pub issuer: Option<String>,
}
impl CertificateFacts {
    pub(crate) fn new(
        status: &'static str,
        subject: Option<String>,
        issuer: Option<String>,
    ) -> Self {
        fn clean(s: String) -> Option<String> {
            let value = s.trim();
            if value.is_empty() || value.chars().count()>256 || value.chars().any(|c| c.is_control() || matches!(c,'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')) {None} else {Some(value.to_owned())}
        }
        Self {
            status,
            subject: subject.and_then(clean),
            issuer: issuer.and_then(clean),
        }
    }
    pub(crate) fn unavailable() -> Self {
        Self::new("not-exposed", None, None)
    }
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SiteInfo {
    pub tab_id: String,
    pub nav_id: u64,
    pub origin: Option<String>,
    pub state: &'static str,
    pub certificate: CertificateFacts,
    pub route_state: &'static str,
    pub egress: Option<String>,
    pub private: bool,
    pub rules: Option<super::site_rules::SiteRules>,
    pub permission_engine: &'static str,
}
#[derive(Clone, PartialEq, Eq)]
struct Document {
    url: Option<String>,
    origin: Option<String>,
    state: &'static str,
    view: u64,
    version: u64,
    generation: String,
}
fn document(
    i: &Inner,
    caller: &str,
    lease: &str,
    epoch: u64,
    tab: &str,
    nav: u64,
) -> Result<Document, BrowserError> {
    let owner = validate_lease(&i.session, caller, lease, epoch)?;
    let g = i
        .session
        .group(&owner.group_id)
        .filter(|g| g.window_label == caller && g.active_tab_id.as_deref() == Some(tab))
        .ok_or_else(|| BrowserError::stale_owner("site-active-tab"))?;
    let t = g
        .tabs
        .iter()
        .find(|t| t.id == tab && t.nav_id == nav)
        .ok_or_else(|| BrowserError::stale_owner("site-navigation"))?;
    let mut url = None;
    let mut origin = None;
    let state = if t.kind == TabKind::Local {
        "local"
    } else if t
        .error
        .as_ref()
        .is_some_and(|e| e.code == ErrorCode::TlsFailed)
    {
        "tls-rejected"
    } else if t.phase == TabPhase::Loading || t.pending_url.is_some() {
        "pending"
    } else if t.nav_committed
        && !matches!(
            t.phase,
            TabPhase::Failed | TabPhase::Crashed | TabPhase::Blank | TabPhase::Deferred
        )
    {
        if let Some(u) = t
            .committed_url
            .as_deref()
            .and_then(|v| Url::parse(v).ok())
            .filter(|u| {
                matches!(u.scheme(), "https" | "http")
                    && u.host().is_some()
                    && u.username().is_empty()
                    && u.password().is_none()
            })
        {
            let https = u.scheme() == "https";
            origin = Some(u.origin().ascii_serialization());
            url = Some(u.to_string());
            if https { "https" } else { "http" }
        } else {
            "unavailable"
        }
    } else {
        "unavailable"
    };
    Ok(Document {
        url,
        origin,
        state,
        view: t.view_epoch,
        version: i.network_version,
        generation: i.generation.clone(),
    })
}
impl BrowserService {
    pub(crate) fn site_info(
        &self,
        caller: &str,
        lease: &str,
        epoch: u64,
        tab: &str,
        nav: u64,
    ) -> Result<SiteInfo, BrowserError> {
        let (frozen, driver) = {
            let i = self.lock();
            (
                document(&i, caller, lease, epoch, tab, nav)?,
                i.driver.clone(),
            )
        };
        let cert = if frozen.state == "https" {
            frozen
                .url
                .as_deref()
                .and_then(|url| driver.as_ref()?.certificate_facts(tab, frozen.view, url))
                .unwrap_or_else(CertificateFacts::unavailable)
        } else {
            CertificateFacts::new(
                if frozen.state == "tls-rejected" {
                    "rejected"
                } else {
                    "not-applicable"
                },
                None,
                None,
            )
        };
        let i = self.lock();
        if document(&i, caller, lease, epoch, tab, nav)? != frozen {
            return Err(BrowserError::stale_owner("site-document-changed"));
        }
        let (route_state, egress) = match &i.route {
            RouteState::Ready(r)
                if !i.vault_locked && i.route_applied_version == i.network_version =>
            {
                (
                    "applied",
                    Some(
                        if r.is_direct() {
                            "direct"
                        } else {
                            r.mode.as_str()
                        }
                        .to_owned(),
                    ),
                )
            }
            RouteState::Failed(_) => ("blocked", None),
            RouteState::Pending => ("pending", None),
            _ => ("unavailable", None),
        };
        let rules = frozen
            .origin
            .as_deref()
            .and_then(|origin| self.site_rule_rows(&i, origin).ok());
        let permission_engine = if i.driver.is_none() {
            "unattached"
        } else if cfg!(windows) {
            "webview2"
        } else if cfg!(target_os = "linux") {
            "webkitgtk"
        } else if cfg!(target_os = "macos") {
            "wkwebview"
        } else {
            "unattached"
        };
        Ok(SiteInfo {
            permission_engine,
            rules,
            tab_id: tab.into(),
            nav_id: nav,
            origin: frozen.origin,
            state: frozen.state,
            certificate: cert,
            route_state,
            egress,
            private: self.paths.private_browser(),
        })
    }
}

impl BrowserService {
    /// Revocation can only target a capability of the current committed page;
    /// neither an origin nor a storage partition comes from the renderer.
    pub(crate) fn site_revoke(
        &self,
        caller: &str,
        lease: &str,
        epoch: u64,
        tab: &str,
        nav: u64,
        revision: u64,
        capability: taomni_browser_routing::site_permissions::Capability,
    ) -> Result<(), BrowserError> {
        let mut i = self.lock();
        super::session_ops::ensure_not_vault_locked(&i)?;
        let doc = document(&i, caller, lease, epoch, tab, nav)?;
        let origin = doc
            .origin
            .ok_or_else(|| BrowserError::stale_owner("site-navigation"))?;
        if i.site_rules.revision() != revision {
            return Err(BrowserError::stale_owner("site-rule-changed"));
        }
        let key = taomni_browser_routing::site_permissions::Key::at(&origin, capability)
            .map_err(BrowserError::policy_denied)?;
        self.forget_site_rule(&mut i, &key)
    }
}
