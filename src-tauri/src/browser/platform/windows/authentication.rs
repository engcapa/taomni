//! Tie a WebView2 proxy challenge to the physical view and its current listener.
//! The SDK reports the proxy URI for proxy requests. Never answer an arbitrary
//! site's HTTP authentication with either upstream credentials or a relay token.
use super::{PlatformInner, handlers::take_uri, proxy_failed, view_guard};
use crate::browser::model::BrowserError;
use std::sync::Arc;
use taomni_browser_routing::proxy_challenge::{Subject, subject};
use webview2_com::BasicAuthenticationRequestedEventHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2, ICoreWebView2_10};
use windows::core::{Interface, PCWSTR};
use zeroize::Zeroizing;

pub(super) fn attach(
    view: &ICoreWebView2,
    inner: &Arc<PlatformInner>,
    tab: &str,
) -> Result<(), BrowserError> {
    let snapshot = inner.route_snapshot()?;
    if !snapshot.authenticated {
        return Ok(());
    }
    let required = view
        .cast::<ICoreWebView2_10>()
        .map_err(|_| proxy_failed("proxy-auth-runtime"))?;
    let key = snapshot.key;
    let inner = inner.clone();
    let tab = tab.to_owned();
    let mut registration = 0;
    unsafe {
        required
            .add_BasicAuthenticationRequested(
                &BasicAuthenticationRequestedEventHandler::create(Box::new(move |sender, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let Some(view) = sender else {
                        return args.SetCancel(true);
                    };
                    if view_guard::current_download_origin(&inner, &tab, &view).is_none() {
                        return args.SetCancel(true);
                    }
                    let uri = take_uri(|p| args.Uri(p));
                    let challenge = take_uri(|p| args.Challenge(p));
                    let Ok(route) = inner.route.lock() else {
                        return args.SetCancel(true);
                    };
                    let Some(lease) = route
                        .lease
                        .as_ref()
                        .filter(|l| l.key == key && !inner.is_blocked())
                    else {
                        return args.SetCancel(true);
                    };
                    let Some((listener, token)) = lease.local() else {
                        return args.SetCancel(true);
                    };
                    if uri.is_empty() || challenge.is_empty() {
                        return args.SetCancel(true);
                    }
                    match subject(listener, &token.realm, &uri, &challenge) {
                        Subject::Site => Ok(()), // ordinary OS sign-in, no host-supplied credentials
                        Subject::Refuse => args.SetCancel(true),
                        Subject::LocalRelay => {
                            // Fail closed if a setter fails after only half the pair is installed.
                            args.SetCancel(true)?;
                            let response = args.Response()?;
                            let wide = |s: &str| {
                                Zeroizing::new(
                                    s.encode_utf16()
                                        .chain(std::iter::once(0))
                                        .collect::<Vec<_>>(),
                                )
                            };
                            let u = wide(&token.username);
                            let p = wide(&token.password);
                            response.SetUserName(PCWSTR(u.as_ptr()))?;
                            response.SetPassword(PCWSTR(p.as_ptr()))?;
                            args.SetCancel(false)
                        }
                    }
                })),
                &mut registration,
            )
            .map_err(|_| proxy_failed("proxy-auth-runtime"))?;
    }
    Ok(())
}
