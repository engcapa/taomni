//! Query COM on the native UI thread, for the exact active view. A setting
//! request is not proof of SmartScreen service reachability or OS consent.
use super::*;
use crate::browser::security_report::Observed;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::core::{BOOL, Interface};

impl PlatformDriver {
    pub(crate) fn view_observations(&self, tab: &str, epoch: u64) -> Observed {
        let Ok(app) = self.attached_app() else {
            return Observed::default();
        };
        let inner = self.inner.clone();
        let id = inner.id;
        let tab = tab.to_owned();
        dispatch_app(&app, inner, move || {
            Ok(state::with_view(id, &tab, |v| {
                if v.runtime.crashed
                    || v.runtime.document_guard.quarantined()
                    || v.runtime.view_epoch != epoch
                {
                    return Observed::default();
                }
                let web = &v.webview;
                let reputation = (|| unsafe {
                    let settings = web.Settings().ok()?.cast::<ICoreWebView2Settings8>().ok()?;
                    let mut required = BOOL::default();
                    settings.IsReputationCheckingRequired(&mut required).ok()?;
                    Some(required.as_bool())
                })();
                let tracking = (|| unsafe {
                    let profile = web
                        .cast::<ICoreWebView2_13>()
                        .ok()?
                        .Profile()
                        .ok()?
                        .cast::<ICoreWebView2Profile3>()
                        .ok()?;
                    let mut level = COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_NONE;
                    profile.PreferredTrackingPreventionLevel(&mut level).ok()?;
                    match level {
                        COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_NONE => Some(false),
                        COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BASIC
                        | COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BALANCED
                        | COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_STRICT => Some(true),
                        _ => None,
                    }
                })();
                Observed {
                    reputation_requested: reputation,
                    tracking_prevention: tracking,
                    ..Default::default()
                }
            })
            .unwrap_or_default())
        })
        .unwrap_or_default()
    }
}
