//! Record the native getters for this particular GTK context. A late cookie
//! callback for an earlier context cannot overwrite its replacement.
use crate::browser::security_report::Observed;
use std::sync::{Arc, Mutex};
use webkit2gtk::{
    CookieAcceptPolicy, CookieManagerExt, WebContext, WebContextExt, WebsiteDataManager,
    WebsiteDataManagerExt,
};
#[derive(Default)]
pub(super) struct Proofs {
    state: Mutex<(u64, Observed)>,
}
impl Proofs {
    pub fn clear(&self) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.0 = s.0.wrapping_add(1);
        s.1 = Default::default()
    }
    pub fn snapshot(&self) -> Observed {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .1
            .clone()
    }
    pub fn view_rtc(&self, disabled: bool) {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.1.web_rtc_disabled = Some(disabled && s.1.web_rtc_disabled.unwrap_or(true))
    }
    pub fn context(self: &Arc<Self>, ctx: &WebContext, manager: &WebsiteDataManager) {
        let stamp = {
            let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
            s.0 = s.0.wrapping_add(1);
            s.1 = Observed {
                process_sandbox: Some(ctx.is_sandbox_enabled()),
                tracking_prevention: Some(manager.is_itp_enabled()),
                ..Default::default()
            };
            s.0
        };
        if let Some(cm) = manager.cookie_manager() {
            let weak = Arc::downgrade(self);
            cm.accept_policy(None::<&gtk::gio::Cancellable>, move |r| {
                if let Some(this) = weak.upgrade() {
                    let mut s = this.state.lock().unwrap_or_else(|e| e.into_inner());
                    if s.0 == stamp {
                        s.1.third_party_cookies = match r {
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
