use super::*;
use crate::browser::security_report::Observed;
use objc2_foundation::{NSBundle, NSObjectProtocol, NSString, ns_string};

/// Read the actually loaded WebKit bundle, never the OS version or Safari
/// marketing version. Do not unload a framework used by existing windows.
pub(super) fn webkit_build() -> Option<String> {
    unsafe {
        let bundle = NSBundle::bundleWithIdentifier(ns_string!("com.apple.WebKit"))?;
        let dict = bundle.infoDictionary()?;
        let value = dict
            .objectForKey(ns_string!("CFBundleVersion"))?
            .downcast::<NSString>()
            .ok()?;
        let v = value.to_string();
        let s = format!("WKWebView {v}");
        crate::browser::security_report::version(&s).map(|_| s)
    }
}
impl PlatformDriver {
    pub(crate) fn view_observations(&self, tab: &str, epoch: u64) -> Observed {
        let Ok(app) = self.attached_app() else {
            return Default::default();
        };
        let id = self.inner.id;
        let tab = tab.to_owned();
        dispatch_main(&app, move || {
            Ok(state::with_view(id, &tab, |v| {
                if v.runtime.crashed
                    || v.runtime.document_guard.quarantined()
                    || v.runtime.view_epoch != epoch
                {
                    return Observed::default();
                }
                let config = unsafe { v.webview.configuration() };
                let p = unsafe { config.preferences() };
                let media = config
                    .respondsToSelector(objc2::sel!(mediaTypesRequiringUserActionForPlayback))
                    .then(|| unsafe {
                        use objc2_web_kit::WKAudiovisualMediaTypes as M;
                        config
                            .mediaTypesRequiringUserActionForPlayback()
                            .contains(M::Audio | M::Video)
                    });
                let fullscreen = p
                    .respondsToSelector(objc2::sel!(isElementFullscreenEnabled))
                    .then(|| unsafe { p.isElementFullscreenEnabled() });
                let read = p
                    .respondsToSelector(objc2::sel!(isFraudulentWebsiteWarningEnabled))
                    .then(|| unsafe { p.isFraudulentWebsiteWarningEnabled() });
                Observed {
                    view_adapter: Some("wk"),
                    media_requires_gesture: media,
                    element_fullscreen: fullscreen,
                    reputation_requested: read,
                    ..Default::default()
                }
            })
            .unwrap_or_default())
        })
        .unwrap_or_default()
    }
}
