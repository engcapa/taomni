//! Pair a physical OS permission deferral with a foreground committed source.
//! An origin alone, a known ID alone, or a transferred browser tab is not a
//! reusable permission. OS/device restrictions still apply after approval.
use super::{
    model::*,
    service::{BrowserService, Inner},
    session_ops::ActionCtx,
};
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};
use taomni_browser_routing::site_permissions::{Capability, Choice, Key};
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Binding {
    window: String,
    tab: String,
    nav: u64,
    view: u64,
    lease: String,
    epoch: u64,
    generation: String,
    network: u64,
    revision: u64,
}
#[derive(Clone)]
struct Request {
    binding: Binding,
    keys: Vec<Key>,
    unknown: Vec<Key>,
    until: Instant,
}
#[derive(Default)]
pub(crate) struct Requests {
    pending: HashMap<String, Request>,
    prompts: VecDeque<Instant>,
}
fn denied() -> BrowserError {
    BrowserError::stale_owner("site-permission-request")
}
pub(super) fn live(
    i: &Inner,
    window: &str,
    tab: &str,
    origin: &str,
) -> Result<Binding, BrowserError> {
    if i.down || i.exiting || i.site_clear_pending {
        return Err(denied());
    }
    i.admit_network()?;
    let l = i.session.active_lease_for(window).ok_or_else(denied)?;
    let t = i
        .session
        .group(&l.group_id)
        .filter(|g| g.window_label == window && g.active_tab_id.as_deref() == Some(tab))
        .and_then(|g| g.tabs.iter().find(|t| t.id == tab))
        .ok_or_else(denied)?;
    if !t.nav_committed
        || !t.view_ready
        || t.kind != TabKind::Web
        || t.pending_url.is_some()
        || t.error.is_some()
        || !matches!(t.phase, TabPhase::Ready | TabPhase::Stopped)
    {
        return Err(denied());
    }
    let doc = Key::at(
        t.committed_url.as_deref().ok_or_else(denied)?,
        Capability::Camera,
    )
    .map_err(|_| denied())?;
    if doc.origin != origin {
        return Err(denied());
    }
    Ok(Binding {
        window: window.into(),
        tab: tab.into(),
        nav: t.nav_id,
        view: t.view_epoch,
        lease: l.lease_id.clone(),
        epoch: l.epoch,
        generation: i.generation.clone(),
        network: i.network_version,
        revision: i.site_rules.revision(),
    })
}
fn keys(origin: &str, kind: &str) -> Result<Vec<Key>, BrowserError> {
    let caps = match Capability::parse(kind) {
        Some(Capability::CameraMicrophone) => vec![Capability::Camera, Capability::Microphone],
        Some(
            c @ (Capability::Camera
            | Capability::Microphone
            | Capability::Geolocation
            | Capability::Notifications
            | Capability::ClipboardRead
            | Capability::AutomaticDownloads
            | Capability::Autoplay),
        ) => vec![c],
        _ => return Err(BrowserError::policy_denied("site-capability")),
    };
    caps.into_iter()
        .map(|cap| Key::at(origin, cap).map_err(BrowserError::policy_denied))
        .collect()
}
impl BrowserService {
    fn native_site_reply(&self, id: &str, window: &str, allow: bool) -> Result<(), BrowserError> {
        #[cfg(test)]
        if self.app_handle().is_none() {
            let mut t = self.test.lock().unwrap();
            if t.site_replies.iter().any(|(seen, _)| seen == id) {
                return Err(denied());
            }
            t.site_replies.push((id.into(), allow));
            return Ok(());
        }
        let a = self.app_handle().ok_or_else(denied)?;
        super::site_pending::reply(&a, id, window, allow)
    }
    pub(super) fn site_requested(
        &self,
        i: &mut Inner,
        id: &str,
        window: &str,
        tab: &str,
        origin: &str,
        kind: &str,
        epoch: Option<u64>,
    ) {
        let prepared = (|| {
            let binding = live(i, window, tab, origin)?;
            if epoch != Some(binding.view)
                || id.is_empty()
                || id.len() > 96
                || i.site_requests.pending.contains_key(id)
            {
                return Err(denied());
            }
            let keys = keys(origin, kind)?;
            let ledger = self.site_ledger()?;
            let mut unknown = Vec::new();
            for k in &keys {
                match i.site_rules.decision(&ledger, k) {
                    Some(false) => return Err(denied()),
                    Some(true) => {}
                    None => unknown.push(k.clone()),
                }
            }
            Ok(Request {
                binding,
                keys,
                unknown,
                until: Instant::now() + Duration::from_secs(50),
            })
        })();
        let Ok(req) = prepared else {
            let _ = self.native_site_reply(id, window, false);
            return;
        };
        if req.unknown.is_empty() {
            let _ = self.native_site_reply(id, window, true);
            return;
        }
        let n = Instant::now();
        let pool = &mut i.site_requests;
        pool.pending.retain(|_, r| r.until > n);
        pool.prompts
            .retain(|at| n.saturating_duration_since(*at) < Duration::from_secs(30));
        if pool.pending.len() >= 16
            || pool.prompts.len() >= 8
            || pool.pending.values().any(|r| r.binding.window == window)
        {
            let _ = self.native_site_reply(id, window, false);
            return;
        }
        pool.prompts.push_back(n);
        pool.pending.insert(id.into(), req);
        self.push_notice(
            i,
            window,
            Some(tab),
            "site-permission",
            Some(id),
            Some(&format!("site-permission:{kind}")),
            Some(origin),
        );
    }
    pub(super) fn answer_site(
        &self,
        i: &mut Inner,
        ctx: &ActionCtx,
        tab: &str,
        request: &str,
        choice: Choice,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let r = i
            .site_requests
            .pending
            .get(request)
            .filter(|r| {
                r.binding.window == ctx.window
                    && r.binding.lease == ctx.lease_id
                    && r.binding.epoch == ctx.epoch
                    && r.binding.tab == tab
            })
            .ok_or_else(denied)?;
        let valid = r.until > Instant::now()
            && live(i, &ctx.window, tab, &r.keys[0].origin).is_ok_and(|b| b == r.binding);
        let r = i.site_requests.pending.remove(request).ok_or_else(denied)?;
        if !valid {
            let _ = self.native_site_reply(request, &ctx.window, false);
            return Err(denied());
        }
        // No lasting grant when the originating OS operation was replaced,
        // timed out or its document/route changed while a dialog was open.
        self.native_site_reply(request, &ctx.window, choice.allows())?;
        if !matches!(choice, Choice::AllowOnce | Choice::Deny) {
            self.site_decide_many(i, &r.unknown, choice)?;
        }
        Ok(BrowserApplyResult::accepted(i.session.revision))
    }
}

#[cfg(test)]
mod tests;
