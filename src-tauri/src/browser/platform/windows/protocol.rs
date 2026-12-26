//! An external launch is disabled on entry and held by WebView2 until its
//! original args are completed. Never restart an accepted URL as a fresh OS
//! operation, and never use the current address as the initiating frame.
use super::{
    PlatformInner,
    handlers::{bool_arg, take_uri},
    popup,
    view_guard::live_document_epoch,
};
use crate::browser::model::BrowserError;
use std::{cell::Cell, sync::Arc};
use taomni_browser_routing::{
    protocol::{Details, inspect},
    site_permissions::{Capability, Key},
};
use webview2_com::{LaunchingExternalUriSchemeEventHandler, Microsoft::Web::WebView2::Win32::*};
use windows::Win32::UI::Shell::{ASSOCF_IS_PROTOCOL, ASSOCSTR_FRIENDLYAPPNAME, AssocQueryStringW};
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR};
pub(super) struct Launch {
    pub uri: String,
    pub initiating: String,
    args: ICoreWebView2LaunchingExternalUriSchemeEventArgs,
    hold: ICoreWebView2Deferral,
    completed: Cell<bool>,
}
impl Launch {
    pub(super) fn allow(&self) -> Result<(), BrowserError> {
        if self.completed.get() {
            return Err(BrowserError::stale_owner("protocol"));
        }
        unsafe { self.args.SetCancel(false) }.map_err(|_| BrowserError::unavailable("protocol"))?;
        if unsafe { self.hold.Complete() }.is_err() {
            let _ = unsafe { self.args.SetCancel(true) };
            return Err(BrowserError::unavailable("protocol"));
        }
        self.completed.set(true);
        Ok(())
    }
}
impl Drop for Launch {
    fn drop(&mut self) {
        if !self.completed.replace(true) {
            unsafe {
                let _ = self.args.SetCancel(true);
                let _ = self.hold.Complete();
            }
        }
    }
}
pub(super) fn details(uri: &str, native: bool) -> Option<Details> {
    let mut d = inspect(uri, native)?;
    let mut buf = [0u16; 256];
    let mut size = buf.len() as u32;
    let key = HSTRING::from(d.scheme.as_str());
    let ok = unsafe {
        AssocQueryStringW(
            ASSOCF_IS_PROTOCOL,
            ASSOCSTR_FRIENDLYAPPNAME,
            &key,
            PCWSTR::null(),
            Some(PWSTR(buf.as_mut_ptr())),
            &mut size,
        )
    };
    if ok.is_ok() && size > 1 && size as usize <= buf.len() {
        d.application = String::from_utf16(&buf[..size as usize - 1])
            .ok()
            .filter(|s| {
                !s.trim().is_empty()
                    && !s.chars().any(|c| {
                        c.is_control()
                            || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                    })
            })
    }
    d.can_remember &= d.application.is_some();
    Some(d)
}
// Only fixed native observation stages in the isolated QA application. Never
// record the scheme, target, origin, handler name or disposition chosen by a user.
#[derive(Debug)]
enum ReviewObservation {
    InterfaceUnavailable,
    HookUnavailable,
    HookInstalled,
    OriginalCancelledOnEntry,
    OriginalDeferralReceived,
}

fn observe(qa: bool, observation: ReviewObservation) {
    if qa {
        log::info!(target: "taomni::qa::browser_protocol", "native protocol review: {observation:?}");
    }
}

pub(super) fn attach(webview: &ICoreWebView2, inner: &Arc<PlatformInner>, tab: &str) -> bool {
    let qa = inner
        .app()
        .is_some_and(|app| app.config().identifier == crate::QA_APP_ID);
    let Ok(engine) = webview.cast::<ICoreWebView2_18>() else {
        observe(qa, ReviewObservation::InterfaceUnavailable);
        return false;
    };
    let inner = inner.clone();
    let tab = tab.to_string();
    let mut token = 0;
    let installed = unsafe {
        engine.add_LaunchingExternalUriScheme(
            &LaunchingExternalUriSchemeEventHandler::create(Box::new(move |sender, args| {
                let Some(args) = args else { return Ok(()) };
                args.SetCancel(true)?;
                observe(qa, ReviewObservation::OriginalCancelledOnEntry);
                let Some(sender) = sender else { return Ok(()) };
                if inner.is_blocked()
                    || !inner.route_configured()
                    || live_document_epoch(&inner, &tab, &sender).is_none()
                    || !bool_arg(|p| args.IsUserInitiated(p))
                {
                    return Ok(());
                }
                let uri = take_uri(|p| args.Uri(p));
                let Some(detail) = inspect(&uri, true) else {
                    return Ok(());
                };
                let Ok(key) = Key::at(
                    &take_uri(|p| args.InitiatingOrigin(p)),
                    Capability::External(detail.scheme),
                ) else {
                    return Ok(());
                };
                if let Ok(hold) = args.GetDeferral() {
                    observe(qa, ReviewObservation::OriginalDeferralReceived);
                    popup::launch(
                        &inner,
                        &tab,
                        Launch {
                            uri,
                            initiating: key.origin,
                            args,
                            hold,
                            completed: Cell::new(false),
                        },
                    );
                }
                Ok(())
            })),
            &mut token,
        )
    }
    .is_ok();
    observe(
        qa,
        if installed {
            ReviewObservation::HookInstalled
        } else {
            ReviewObservation::HookUnavailable
        },
    );
    installed
}
