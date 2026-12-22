//! WebView2 owns the navigation. Core only supplies an unused, managed target.
//! COM arguments and deferrals stay on the browser STA, even during consent.
use super::super::decide::{self, NavigationVerdict};
use super::handlers::{bool_arg, take_uri};
use super::view_guard::live_document_epoch;
use super::{PlatformDriver, PlatformInner, dispatch_app, ops, state, view};
use crate::browser::driver::{DriverEvent, ViewSpec};
use crate::browser::model::BrowserError;
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{NewWindowRequestedEventHandler, WindowCloseRequestedEventHandler};
use windows::core::{HSTRING, Interface};

const TIMEOUT: Duration = Duration::from_secs(60);

struct Deferred {
    args: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

impl Drop for Deferred {
    fn drop(&mut self) {
        // SetHandled(true) was set before deferring. No default window on error.
        unsafe {
            let _ = self.deferral.Complete();
        }
    }
}

enum Action {
    Window(Deferred),
    // Legacy NewWindowRequested can establish its original frame, but has
    // no native external-launch deferral: never eligible for remembered allow.
    ExternalOnce { uri: String, initiating: String },
    Launch(super::protocol::Launch),
}

struct Pending {
    driver: u64,
    source: String,
    webview: ICoreWebView2,
    document: u64,
    epoch: u64,
    route: String,
    origin: String,
    protocol: Option<taomni_browser_routing::protocol::Details>,
    expires: Instant,
    action: Action,
}

thread_local! {
    static REQUESTS: RefCell<HashMap<String, Pending>> = RefCell::new(HashMap::new());
}

fn take(id: &str) -> Option<Pending> {
    REQUESTS.with(|all| all.borrow_mut().remove(id))
}

pub(super) fn invalidate(inner: &PlatformInner, tab: &str) {
    state::with_view(inner.id, tab, |entry| {
        entry.runtime.document = entry.runtime.document.wrapping_add(1);
    });
    // Completing deferrals can re-enter the engine. Release all borrows first.
    let ids = REQUESTS.with(|all| {
        all.borrow()
            .iter()
            .filter(|(_, p)| p.driver == inner.id && p.source == tab)
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>()
    });
    for id in ids {
        drop(take(&id));
    }
}

fn origin(uri: &str) -> Option<String> {
    let safe = decide::validate_target_url(uri).ok()?;
    Some(url::Url::parse(&safe).ok()?.origin().ascii_serialization())
}

fn offer(inner: &Arc<PlatformInner>, tab: &str, action: Action, gesture: bool) -> bool {
    let Ok(route) = inner.route_key() else {
        return false;
    };
    if inner.is_blocked() {
        return false;
    }
    let Some((webview, document, view_epoch)) = state::with_view(inner.id, tab, |entry| {
        let times = &mut entry.runtime.popup_times;
        times.retain(|t| t.elapsed() < Duration::from_secs(10));
        if entry.runtime.crashed || entry.runtime.document_guard.quarantined() || times.len() >= 5 {
            return None;
        }
        let view_epoch = entry
            .runtime
            .navigation
            .document_epoch(entry.runtime.view_epoch)?;
        times.push_back(Instant::now());
        Some((entry.webview.clone(), entry.runtime.document, view_epoch))
    })
    .flatten() else {
        return false;
    };
    let Some(top) = origin(&view::current_uri(&webview)) else {
        return false;
    };
    let protocol = match &action {
        Action::Window(popup) => {
            // A grant for the top site never authorizes a third-party iframe.
            let frame = popup
                .args
                .cast::<ICoreWebView2NewWindowRequestedEventArgs3>()
                .and_then(|a| unsafe { a.OriginalSourceFrameInfo() })
                .ok()
                .and_then(|info| origin(&take_uri(|ptr| unsafe { info.Source(ptr) })));
            if !gesture && frame.as_ref() != Some(&top) {
                return false;
            }
            None
        }
        Action::ExternalOnce { uri, initiating } => {
            if !gesture || initiating != &top {
                return false;
            }
            match super::protocol::details(uri, false) {
                Some(d) => Some(d),
                None => return false,
            }
        }
        Action::Launch(launch) => {
            if !gesture || launch.initiating != top {
                return false;
            }
            match super::protocol::details(&launch.uri, true) {
                Some(d) => Some(d),
                None => return false,
            }
        }
    };
    if REQUESTS.with(|all| all.borrow().len() >= 64) {
        return false;
    }
    let request = crate::browser::session::new_id("popup");
    let pending = Pending {
        driver: inner.id,
        source: tab.into(),
        webview,
        document,
        epoch: view_epoch,
        route,
        origin: top.clone(),
        protocol: protocol.clone(),
        expires: Instant::now() + TIMEOUT,
        action,
    };
    REQUESTS.with(|all| all.borrow_mut().insert(request.clone(), pending));
    let weak = Arc::downgrade(inner);
    let expiry_id = request.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(TIMEOUT).await;
        if let Some(app) = weak.upgrade().and_then(|i| i.app()) {
            let _ = app.run_on_main_thread(move || drop(take(&expiry_id)));
        }
    });
    inner.emit_view(
        view_epoch,
        DriverEvent::Popup {
            tab_id: tab.into(),
            request,
            origin: top,
            gesture,
            protocol,
        },
    );
    true
}

/// Before the initial document commits this controller has no child frames.
/// Preserve POST/unknown as non-replayable even if no resource event arrives.
pub(super) fn observe_first_document(
    inner: &PlatformInner,
    tab: &str,
    args: &ICoreWebView2WebResourceRequestedEventArgs,
    request: &ICoreWebView2WebResourceRequest,
) {
    let mut kind = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
    if unsafe { args.ResourceContext(&mut kind) }.is_err()
        || kind != COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT
    {
        return;
    }
    let Some((initial, view_epoch)) = state::with_view(inner.id, tab, |v| {
        if v.runtime.crashed || v.runtime.document_guard.quarantined() {
            return None;
        }
        let view_epoch = v.runtime.navigation.document_epoch(v.runtime.view_epoch)?;
        v.runtime
            .popup_document
            .take()
            .map(|initial| (initial, view_epoch))
    })
    .flatten() else {
        return;
    };
    let Ok(mut expected) = url::Url::parse(&initial) else {
        return;
    };
    let Ok(mut actual) = url::Url::parse(&take_uri(|p| unsafe { request.Uri(p) })) else {
        return;
    };
    expected.set_fragment(None);
    actual.set_fragment(None);
    if actual != expected {
        return;
    }
    let method = take_uri(|p| unsafe { request.Method(p) });
    if !matches!(method.as_str(), "GET" | "POST") {
        return;
    }
    if let Ok(url) = decide::validate_target_url(&initial) {
        inner.emit_view(
            view_epoch,
            DriverEvent::LoadStarted {
                tab_id: tab.into(),
                url,
                method: Some(method),
                is_main_frame: true,
                user_gesture: false,
                is_redirect: false,
            },
        );
    }
}

fn allowed_external(uri: &str) -> bool {
    taomni_browser_routing::protocol::inspect(uri, false).is_some()
}
pub(super) fn launch(
    inner: &Arc<PlatformInner>,
    tab: &str,
    launch: super::protocol::Launch,
) -> bool {
    offer(inner, tab, Action::Launch(launch), true)
}
pub(super) fn attach(
    webview: &ICoreWebView2,
    inner: &Arc<PlatformInner>,
    tab: &str,
) -> Result<(), BrowserError> {
    let inner = inner.clone();
    let tab = tab.to_string();
    let probe = super::popup_probe::attach(&inner, webview);
    let mut token = 0;
    unsafe {
        webview
            .add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(move |sender, args| {
                    let Some(args) = args else { return Ok(()) };
                    args.SetHandled(true)?;
                    let Some(sender) = sender else { return Ok(()) };
                    let Some(view_epoch) = live_document_epoch(&inner, &tab, &sender) else {
                        return Ok(());
                    };
                    let uri = take_uri(|ptr| args.Uri(ptr));
                    let gesture = bool_arg(|ptr| args.IsUserInitiated(ptr));
                    if let Some(probe) = &probe {
                        probe.requested(gesture);
                    }
                    let allowed = match decide::classify_navigation_url(&uri) {
                        NavigationVerdict::Allow => {
                            let source = args
                                .cast::<ICoreWebView2NewWindowRequestedEventArgs3>()
                                .and_then(|a| a.OriginalSourceFrameInfo())
                                .ok()
                                .and_then(|f| origin(&take_uri(|p| f.Source(p))));
                            state::with_view(inner.id, &tab, |v| {
                                matches!(
                                    decide::scoped_navigation(
                                        &uri,
                                        Some(&v.runtime.document_guard.development_origin),
                                        source.as_deref(),
                                        false
                                    ),
                                    NavigationVerdict::Allow
                                )
                            })
                            .unwrap_or(false)
                        }
                        NavigationVerdict::AllowBlank => uri == "about:blank" && gesture,
                        NavigationVerdict::External { scheme } => {
                            let frame = args
                                .cast::<ICoreWebView2NewWindowRequestedEventArgs3>()
                                .and_then(|a| a.OriginalSourceFrameInfo())
                                .ok()
                                .and_then(|f| origin(&take_uri(|p| f.Source(p))));
                            if !gesture
                                || !allowed_external(&uri)
                                || !frame.is_some_and(|initiating| {
                                    offer(
                                        &inner,
                                        &tab,
                                        Action::ExternalOnce {
                                            uri: uri.clone(),
                                            initiating,
                                        },
                                        true,
                                    )
                                })
                            {
                                inner.emit_view(
                                    view_epoch,
                                    DriverEvent::ExternalProtocol {
                                        tab_id: tab.clone(),
                                        scheme,
                                    },
                                );
                            }
                            return Ok(());
                        }
                        _ => false,
                    };
                    if allowed
                        && let Ok(deferral) = args.GetDeferral()
                        && offer(
                            &inner,
                            &tab,
                            Action::Window(Deferred { args, deferral }),
                            gesture,
                        )
                    {
                        return Ok(());
                    }
                    inner.emit_view(
                        view_epoch,
                        DriverEvent::NewWindowBlocked {
                            tab_id: tab.clone(),
                            url: String::new(),
                            reason: "popup".into(),
                        },
                    );
                    Ok(())
                })),
                &mut token,
            )
            .map_err(|_| BrowserError::unavailable("new-window"))
    }
}

impl Pending {
    fn valid(&self, inner: &PlatformInner, label: &str) -> bool {
        Instant::now() < self.expires
            && !inner.is_blocked()
            && inner.route_key().ok().as_ref() == Some(&self.route)
            && state::with_view(inner.id, &self.source, |v| {
                v.webview == self.webview
                    && v.window_label == label
                    && origin(&view::current_uri(&v.webview)).as_ref() == Some(&self.origin)
                    && v.runtime.document == self.document
                    && !v.runtime.crashed
                    && !v.runtime.document_guard.quarantined()
                    && v.runtime.navigation.document_epoch(v.runtime.view_epoch) == Some(self.epoch)
            }) == Some(true)
    }
}

impl PlatformDriver {
    pub(crate) fn answer_popup(
        &self,
        request: String,
        source: String,
        spec: ViewSpec,
        allow: bool,
    ) -> Result<Option<String>, BrowserError> {
        let inner = self.inner.clone();
        let app = inner
            .app()
            .ok_or_else(|| BrowserError::unavailable("app"))?;
        let deadline = Instant::now() + super::MAIN_THREAD_TIMEOUT;
        dispatch_app(&app, inner.clone(), move || {
            let stale = || BrowserError::stale_owner("popup");
            let pending = take(&request).ok_or_else(stale)?;
            if pending.driver != inner.id
                || pending.source != source
                || !pending.valid(&inner, &spec.window_label)
                || Instant::now() >= deadline
            {
                return Err(stale());
            }
            if !allow {
                return Ok(None);
            }
            if let Some(known) = pending
                .protocol
                .as_ref()
                .and_then(|d| d.application.as_ref())
            {
                let uri = match &pending.action {
                    Action::ExternalOnce { uri, .. } => uri,
                    Action::Launch(op) => &op.uri,
                    _ => return Err(stale()),
                };
                if super::protocol::details(uri, false)
                    .and_then(|d| d.application)
                    .as_ref()
                    != Some(known)
                {
                    return Err(stale());
                }
            }
            match &pending.action {
                Action::Launch(op) => {
                    op.allow()?;
                    Ok(None)
                }
                Action::ExternalOnce { uri, .. } => {
                    use windows::Win32::UI::{
                        Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL,
                    };
                    let result = unsafe {
                        ShellExecuteW(
                            None,
                            windows::core::w!("open"),
                            &HSTRING::from(uri),
                            None,
                            None,
                            SW_SHOWNORMAL,
                        )
                    };
                    if result.0 as isize <= 32 {
                        return Err(BrowserError::unavailable("protocol"));
                    }
                    Ok(None)
                }
                Action::Window(popup) => {
                    let parent =
                        state::with_view(inner.id, &source, |v| v.parent).ok_or_else(stale)?;
                    let tab = spec.tab_id.clone();
                    let label = spec.window_label.clone();
                    // Worker dispatch runs after NewWindowRequested has unwound.
                    // Never call Navigate on this fresh controller.
                    view::ensure_view_main(&inner, parent, spec)?;
                    let bind = || -> Result<(), BrowserError> {
                        if !pending.valid(&inner, &label) || Instant::now() >= deadline {
                            return Err(stale());
                        }
                        let target = state::with_view(inner.id, &tab, |v| v.webview.clone())
                            .ok_or_else(stale)?;
                        let id = tab.clone();
                        let opener = source.clone();
                        let initial = take_uri(|ptr| unsafe { popup.args.Uri(ptr) });
                        state::with_view(inner.id, &tab, |v| {
                            v.runtime.popup_document = Some(initial);
                        });
                        let owner = inner.clone();
                        let mut token = 0;
                        unsafe {
                            target
                                .add_WindowCloseRequested(
                                    &WindowCloseRequestedEventHandler::create(Box::new(
                                        move |sender, _| {
                                            if let Some(view_epoch) =
                                                sender.as_ref().and_then(|sender| {
                                                    live_document_epoch(&owner, &id, sender)
                                                })
                                            {
                                                owner.emit_view(
                                                    view_epoch,
                                                    DriverEvent::PopupClosed {
                                                        opener: opener.clone(),
                                                        tab_id: id.clone(),
                                                    },
                                                );
                                            }
                                            Ok(())
                                        },
                                    )),
                                    &mut token,
                                )
                                .map_err(|_| BrowserError::unavailable("popup-close"))?;
                            popup
                                .args
                                .SetNewWindow(&target)
                                .map_err(|_| BrowserError::unavailable("popup-bind"))?;
                        }
                        Ok(())
                    };
                    if let Err(error) = bind() {
                        ops::destroy_view_main(&inner, &tab);
                        return Err(error);
                    }
                    Ok(Some(pending.origin.clone()))
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_known_application_schemes_reach_consent() {
        assert!(allowed_external("mailto:qa@example.org"));
        for uri in [
            "tauri://localhost",
            "ipc://x",
            "file:///C:/x",
            "javascript:x",
            "ms-settings:x",
            "mailto:a\r\nb",
        ] {
            assert!(!allowed_external(uri));
        }
    }
}
