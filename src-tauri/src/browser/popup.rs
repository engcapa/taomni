//! Windows native popups never pass through the GET-only URL replay path.
use super::driver::ViewSpec;
use super::model::TabPhase;
use super::model::{BrowserApplyResult, BrowserError};
use super::service::{BrowserService, Inner};
use super::session::TabState;
use super::session_ops::{ActionCtx, ensure_unlocked, locate_owned_tab, policy, require_route};
use super::session_tabs::sync_visible_tab;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use taomni_browser_routing::site_permissions::{Capability, Choice, Key};

pub(super) struct Ticket {
    key: Key,
    source: String,
    external: Option<(
        taomni_browser_routing::protocol::Details,
        super::site_requests::Binding,
    )>,
    window: String,
    lease: String,
    epoch: u64,
    generation: String,
    network: u64,
    revision: u64,
    expires: Instant,
}

pub(super) fn context(inner: &Inner, tab: &str) -> Option<ActionCtx> {
    let window = inner.session.tab_window(tab)?;
    let lease = inner.session.active_lease_for(&window)?;
    locate_owned_tab(inner, &lease.group_id, tab).ok()?;
    Some(ActionCtx {
        window,
        group_id: lease.group_id.clone(),
        lease_id: lease.lease_id.clone(),
        epoch: lease.epoch,
    })
}

impl BrowserService {
    pub(super) fn popup_permissions(
        &self,
        revoke: Option<String>,
    ) -> Result<Vec<String>, BrowserError> {
        let mut i = self.lock();
        super::session_ops::ensure_not_vault_locked(&i)?;
        if let Some(origin) = revoke {
            let k = Key::at(&origin, Capability::Popup).map_err(BrowserError::policy_denied)?;
            self.forget_site_rule(&mut i, &k)?;
        }
        Ok(i.site_rules
            .all(&self.site_ledger()?)
            .into_iter()
            .filter(|(r, _)| r.allow && r.key.capability == Capability::Popup)
            .map(|(r, _)| r.key.origin)
            .collect())
    }
    pub(super) fn popup_requested(
        self: &Arc<Self>,
        inner: &mut Inner,
        tab: &str,
        request: String,
        origin: String,
        gesture: bool,
        protocol: Option<taomni_browser_routing::protocol::Details>,
    ) {
        let Some(ctx) = context(inner, tab) else {
            return;
        };
        let cap = protocol
            .as_ref()
            .map(|s| Capability::External(s.scheme.clone()))
            .unwrap_or(Capability::Popup);
        let Ok(key) = Key::at(&origin, cap) else {
            return;
        };
        let now = Instant::now();
        inner.popup_tickets.retain(|_, t| t.expires > now);
        if inner.popup_tickets.len() >= 32 {
            return;
        }
        let external = if let Some(details) = protocol.as_ref() {
            if !gesture {
                return;
            }
            let Ok(binding) = super::site_requests::live(inner, &ctx.window, tab, &key.origin)
            else {
                return;
            };
            Some((details.clone(), binding))
        } else {
            None
        };
        let default = self.site_decision(inner, &key);
        let ticket = Ticket {
            key,
            source: tab.into(),
            external,
            window: ctx.window.clone(),
            lease: ctx.lease_id.clone(),
            epoch: ctx.epoch,
            generation: inner.generation.clone(),
            network: inner.network_version,
            revision: inner.site_rules.revision(),
            expires: now + Duration::from_secs(60),
        };
        inner.popup_tickets.insert(request.clone(), ticket);
        // Protocol launches require their own confirmation. Even an
        // affirmative popup rule never authorizes invoking another program.
        if let Some(details) = protocol {
            if matches!(default, Ok(Some(false)) | Err(_)) {
                let _ = self.answer_popup(inner, &ctx, tab, request, "deny");
                return;
            }
            if details.can_remember && matches!(default, Ok(Some(true))) {
                let _ = self.answer_popup(inner, &ctx, tab, request, "once");
                return;
            }
            self.push_notice(
                inner,
                &ctx.window,
                Some(tab),
                "external-protocol",
                Some(&request),
                Some(&format!("protocol:review:{}", details.scheme)),
                Some(&origin),
            );
            return;
        }
        match default {
            Ok(Some(false)) | Err(_) => {
                let _ = self.answer_popup(inner, &ctx, tab, request, "deny");
            }
            Ok(v) if v == Some(true) || gesture => {
                if self
                    .answer_popup(inner, &ctx, tab, request, "once")
                    .is_err()
                {
                    self.push_notice(
                        inner,
                        &ctx.window,
                        Some(tab),
                        "popup-blocked",
                        None,
                        None,
                        None,
                    );
                }
            }
            _ => self.push_notice(
                inner,
                &ctx.window,
                Some(tab),
                "popup-blocked",
                Some(&request),
                Some("popup-consent"),
                Some(&origin),
            ),
        }
    }

    pub(super) fn protocol_details(
        &self,
        i: &Inner,
        ctx: &ActionCtx,
        tab: &str,
        req: &str,
        reveal: bool,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let t = i
            .popup_tickets
            .get(req)
            .ok_or_else(|| BrowserError::stale_owner("protocol-details"))?;
        let (d, b) = t
            .external
            .as_ref()
            .ok_or_else(|| policy("protocol-details"))?;
        if t.source != tab
            || t.lease != ctx.lease_id
            || t.expires <= Instant::now()
            || &super::site_requests::live(i, &ctx.window, tab, &t.key.origin)? != b
        {
            return Err(BrowserError::stale_owner("protocol-details"));
        }
        let mut value = serde_json::json!({"scheme":d.scheme,"application":d.application,"canRemember":d.can_remember});
        if reveal {
            value["target"] = serde_json::json!(d.target)
        }
        Ok(BrowserApplyResult::with_result(i.session.revision, value))
    }
    pub(super) fn answer_popup(
        self: &Arc<Self>,
        inner: &mut Inner,
        ctx: &ActionCtx,
        source: &str,
        request: String,
        decision: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        locate_owned_tab(inner, &ctx.group_id, source)?;
        ensure_unlocked(inner, source)?;
        let choice = match decision {
            "once" => Choice::AllowOnce,
            "session" => Choice::AllowSession,
            "always" => Choice::AlwaysAllow,
            "deny" => Choice::Deny,
            "always-deny" => Choice::AlwaysDeny,
            _ => return Err(policy("popup")),
        };
        let ticket = inner
            .popup_tickets
            .get(&request)
            .filter(|t| {
                t.source == source
                    && t.window == ctx.window
                    && t.lease == ctx.lease_id
                    && t.epoch == ctx.epoch
                    && t.generation == inner.generation
                    && t.network == inner.network_version
                    && t.revision == inner.site_rules.revision()
                    && t.expires > Instant::now()
            })
            .ok_or_else(|| BrowserError::stale_owner("popup-choice"))?;
        if let Some((d, b)) = &ticket.external {
            if &super::site_requests::live(inner, &ctx.window, source, &ticket.key.origin)? != b {
                return Err(BrowserError::stale_owner("protocol-choice"));
            }
            if !matches!(
                choice,
                Choice::Deny | Choice::AllowOnce | Choice::AlwaysDeny
            ) && !(d.can_remember && choice == Choice::AlwaysAllow)
            {
                return Err(policy("protocol-duration"));
            }
        }
        let key = ticket.key.clone();
        inner.popup_tickets.remove(&request);
        if choice.allows() {
            require_route(inner)?;
        }
        let mut tab = TabState::web(None, String::new(), TabPhase::Loading, false, 1.0);
        let spec = ViewSpec {
            tab_id: tab.id.clone(),
            window_label: ctx.window.clone(),
            url: String::new(),
            zoom: tab.zoom,
            view_epoch: tab.view_epoch,
        };
        let driver = inner
            .driver
            .as_ref()
            .ok_or_else(|| BrowserError::unavailable("driver"))?;
        if let Some(origin) = driver.answer_popup(request, source.into(), spec, choice.allows())? {
            tab.view_ready = true;
            let id = tab.id.clone();
            let group = inner
                .session
                .group_mut(&ctx.group_id)
                .expect("owned source group");
            group.active_tab_id = Some(id.clone());
            group.tabs.push(tab);
            inner.session.touch_active(&ctx.group_id, Some(id.clone()));
            inner.session.bump();
            sync_visible_tab(inner, &ctx.window, &ctx.group_id, Some(&id));
            self.push_snapshot(inner, &ctx.window);
            if origin != key.origin {
                return Err(BrowserError::stale_owner("popup-source"));
            }
        }
        // Only a successfully consumed original native deferral can produce
        // a lasting decision; completion never replays the navigation URL.
        if !matches!(choice, Choice::AllowOnce | Choice::Deny) {
            if self.site_decide(inner, key, choice).is_err() {
                self.push_notice(
                    inner,
                    &ctx.window,
                    Some(source),
                    "STORAGE_FAILED",
                    Some("site-permissions"),
                    None,
                    None,
                );
            }
        }
        Ok(BrowserApplyResult::accepted(inner.session.revision))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::checkpoint::CheckpointTab;
    use crate::browser::session::checkpoint_tab;

    #[test]
    fn popup_post_and_unidentified_requests_are_never_restored_as_get() {
        for method in ["UNKNOWN", "POST"] {
            let mut tab = TabState::web(
                Some("https://example.org/pay".into()),
                String::new(),
                TabPhase::Loading,
                false,
                1.0,
            );
            tab.begin_navigation_known(Some(method.into()), method == "POST");
            assert!(!tab.is_navigation_get());
            assert!(matches!(
                checkpoint_tab(&tab),
                Some(CheckpointTab::Unrestorable { .. })
            ));
        }
    }
}
