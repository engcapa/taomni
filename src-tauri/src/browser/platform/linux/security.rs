//! Native observations and a volatile approval for *already unavailable*
//! process isolation. No operation in this module disables a protection.
use crate::browser::{
    model::{BrowserError, ErrorCode},
    security_report::Observed,
};
use std::sync::{Arc, Mutex};
use webkit2gtk::{
    CookieAcceptPolicy, CookieManagerExt, WebContext, WebContextExt, WebsiteDataManager,
    WebsiteDataManagerExt,
};

#[derive(Default)]
struct State {
    context: u64,
    review: u64,
    accepted: bool,
    observed: Observed,
}
impl State {
    fn expire(&mut self) {
        self.review = self.review.wrapping_add(1);
        self.accepted = false
    }
    fn reset(&mut self, observed: Observed) {
        self.expire();
        self.context = self.context.wrapping_add(1);
        self.observed = observed;
    }
    fn challenge(&self) -> Option<u64> {
        (self.observed.process_sandbox == Some(false) && !self.accepted).then_some(self.review)
    }
    fn accept(&mut self, stamp: u64) -> bool {
        if self.challenge() != Some(stamp) {
            return false;
        }
        self.accepted = true;
        true
    }
    fn permit(&self, ordinary: bool) -> Result<(), BrowserError> {
        match self.observed.process_sandbox {
            Some(true) => Ok(()),
            Some(false) if ordinary && self.accepted => Ok(()),
            Some(false) if ordinary => {
                Err(BrowserError::new(ErrorCode::PolicyDenied, true)
                    .detail("sandbox-consent-required"))
            }
            _ => Err(BrowserError::unavailable("sandbox-required")),
        }
    }
}
#[derive(Default)]
pub(super) struct Proofs {
    state: Mutex<State>,
}
impl Proofs {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn clear(&self) {
        self.lock().reset(Default::default())
    }
    pub fn expire(&self) {
        self.lock().expire()
    }
    pub fn challenge(&self) -> Option<u64> {
        self.lock().challenge()
    }
    pub fn accept(&self, stamp: u64) -> bool {
        self.lock().accept(stamp)
    }
    pub fn permit(&self, ordinary: bool) -> Result<(), BrowserError> {
        self.lock().permit(ordinary)
    }
    pub fn snapshot(&self) -> Observed {
        self.lock().observed.clone()
    }
    pub fn context(self: &Arc<Self>, ctx: &WebContext, manager: &WebsiteDataManager) {
        let stamp = {
            let mut s = self.lock();
            s.reset(Observed {
                process_sandbox: crate::linux_webkit_launch::qualification()
                    .observation(ctx.is_sandbox_enabled()),
                tracking_prevention: Some(manager.is_itp_enabled()),
                ..Default::default()
            });
            s.context
        };
        if let Some(cm) = manager.cookie_manager() {
            let weak = Arc::downgrade(self);
            cm.accept_policy(None::<&gtk::gio::Cancellable>, move |r| {
                if let Some(this) = weak.upgrade() {
                    let mut s = this.lock();
                    if s.context == stamp {
                        s.observed.third_party_cookies = match r {
                            Ok(CookieAcceptPolicy::Always) => Some("allow"),
                            Ok(CookieAcceptPolicy::Never) => Some("block-all"),
                            Ok(CookieAcceptPolicy::NoThirdParty) => Some("block-third-party"),
                            _ => None,
                        };
                    }
                }
            });
        }
    }
}
impl super::PlatformDriver {
    pub(crate) fn security_observations(&self, subject: Option<(&str, u64)>) -> Observed {
        let context = self.inner.security.snapshot();
        let (Some((tab, epoch)), Some(app)) = (subject, self.inner.app()) else {
            return context;
        };
        let sampled_context = context.clone();
        let tab = tab.to_owned();
        let id = self.inner.id;
        super::run_on_main(&app, move || {
            super::state::with_state(id, |state| {
                use webkit2gtk::{SettingsExt, WebViewExt};
                let Some(v) = state.views.get(&tab) else {
                    return sampled_context;
                };
                if super::state::live_view_epoch(&v.runtime, &v.retired) != Some(epoch) {
                    return sampled_context;
                }
                let Some(s) = WebViewExt::settings(&v.view) else {
                    return sampled_context;
                };
                Observed {
                    view_adapter: Some("gtk"),
                    media_requires_gesture: Some(s.is_media_playback_requires_user_gesture()),
                    element_fullscreen: Some(s.enables_fullscreen()),
                    web_rtc_disabled: Some(!s.enables_webrtc()),
                    ..sampled_context
                }
            })
        })
        .unwrap_or(context)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unavailable_consent_is_ordinary_only_nonpersistent_and_never_applies_to_unknown() {
        let mut s = State::default();
        assert!(s.challenge().is_none());
        assert!(s.permit(true).is_err());
        s.reset(Observed {
            process_sandbox: Some(false),
            ..Default::default()
        });
        let stamp = s.challenge().unwrap();
        assert!(s.permit(true).is_err());
        assert!(s.permit(false).is_err());
        assert!(s.accept(stamp));
        assert!(!s.accept(stamp));
        assert!(s.permit(true).is_ok());
        assert!(s.permit(false).is_err());
        s.expire();
        assert!(!s.accept(stamp));
        assert!(s.permit(true).is_err());
        let after = s.challenge().unwrap();
        s.reset(Observed {
            process_sandbox: Some(true),
            ..Default::default()
        });
        assert!(!s.accept(after));
        assert!(s.permit(false).is_ok());
        assert!(s.challenge().is_none());
        s.reset(Default::default());
        assert!(!s.accept(after));
        assert!(s.permit(true).is_err());
    }
}
