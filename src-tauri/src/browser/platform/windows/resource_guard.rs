//! Refuse protected or uninspectable original requests. A trusted normal
//! resource still uses the existing exact-address/source policy, unchanged.
use super::super::windows_observation::{Observations, Stage};
use super::super::windows_resource::{Outcome, Refusal, ResourceClass, enforce, reason};
use super::handlers::{fetch_same_origin, take_uri};
use super::view_guard::{live_document_epoch, live_view_epoch};
use super::{PlatformInner, state};
use crate::browser::{driver::DriverEvent, model::BrowserError, policy};
use std::sync::Arc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::WebResourceRequestedEventHandler;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::IStream;
use windows::core::{Interface, w};

struct Guard {
    env: ICoreWebView2Environment,
    inner: Arc<PlatformInner>,
    tab: String,
    events: Observations,
    physical: usize,
}

impl Guard {
    fn deny(
        &self,
        sender: Option<&ICoreWebView2>,
        args: Option<&ICoreWebView2WebResourceRequestedEventArgs>,
        owner: Option<u64>,
        document: Option<u64>,
        why: Refusal,
        class: ResourceClass,
    ) -> windows::core::Result<()> {
        let response = || {
            args.is_some_and(|args| {
                let stream: Option<IStream> = None;
                unsafe {
                    self.env
                        .CreateWebResourceResponse(
                            stream.as_ref(),
                            403,
                            w!("Forbidden"),
                            w!("Content-Type: text/plain\r\n"),
                        )
                        .and_then(|response| args.SetResponse(&response))
                        .is_ok()
                }
            })
        };
        // COM can re-enter the message loop. Recheck the very same owner
        // after attempting the response and before submitting Stop.
        let original = || {
            owner.is_some()
                && sender.and_then(|s| live_view_epoch(&self.inner, &self.tab, s)) == owner
        };
        let outcome = enforce(response, original, || {
            sender.is_some_and(|s| unsafe { s.Stop().is_ok() })
        });
        let installed = outcome == Outcome::ResponseInstalled;
        let stage = if installed {
            Stage::ResourceDenialApplied
        } else {
            Stage::ResourceDenialNotInstalled
        };
        if let Some(n) = self.events.next(stage) {
            log::info!(target:"taomni::qa::browser_events",
                "original native event: {stage:?} {n}; refusal={why:?} class={class:?} outcome={outcome:?}");
        }
        if !installed {
            // A requested Stop is not a successfully installed response. Do
            // not publish a successful denial receipt or synthesize a page.
            return Err(windows::core::Error::from_hresult(E_FAIL));
        }
        if let Some(epoch) = document.filter(|e| {
            sender.and_then(|s| live_document_epoch(&self.inner, &self.tab, s)) == Some(*e)
        }) {
            let kind = match why {
                Refusal::Reserved => "reserved-address",
                Refusal::Credentials => "navigation-blocked",
                Refusal::MissingEvent | Refusal::MissingRequest | Refusal::UnknownAddress => {
                    "native-resource-unverified"
                }
                _ => "local-address-scope",
            };
            self.inner.emit_view(
                epoch,
                DriverEvent::PermissionDenied {
                    tab_id: self.tab.clone(),
                    kind: kind.into(),
                },
            );
        }
        Ok(())
    }

    fn inspect(
        &self,
        sender: Option<&ICoreWebView2>,
        args: Option<&ICoreWebView2WebResourceRequestedEventArgs>,
    ) -> windows::core::Result<()> {
        let sender = sender.filter(|view| view.as_raw() as usize == self.physical);
        let owner = sender.and_then(|s| live_view_epoch(&self.inner, &self.tab, s));
        let document = sender.and_then(|s| live_document_epoch(&self.inner, &self.tab, s));
        let deny = |why, class| self.deny(sender, args, owner, document, why, class);
        let Some(args) = args else {
            return deny(Refusal::MissingEvent, ResourceClass::Unknown);
        };
        let Ok(request) = (unsafe { args.Request() }) else {
            return deny(Refusal::MissingRequest, ResourceClass::Unknown);
        };
        if document.is_some() {
            super::popup::observe_first_document(&self.inner, &self.tab, args, &request);
        }
        let uri = take_uri(|p| unsafe { request.Uri(p) });
        let Ok(parsed) = url::Url::parse(&uri) else {
            return deny(Refusal::UnknownAddress, ResourceClass::Unknown);
        };
        if !matches!(parsed.scheme(), "http" | "https") {
            return Ok(());
        }
        // NavigationStarting cancellation alone does not establish that a
        // corresponding resource request was stopped before network I/O.
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return deny(Refusal::Credentials, ResourceClass::Unknown);
        }
        let reserved = policy::is_reserved_address(&parsed);
        if !reserved && !taomni_browser_routing::address_space::protected(&parsed) {
            return Ok(());
        }
        let same = fetch_same_origin(unsafe { request.Headers() });
        let mut context = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
        let class = if unsafe { args.ResourceContext(&mut context) }.is_err() {
            ResourceClass::Unknown
        } else if context != COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT {
            ResourceClass::Subresource
        } else if take_uri(|p| unsafe { request.Method(p) }) == "GET" {
            ResourceClass::DocumentGet
        } else {
            ResourceClass::OtherDocument
        };
        let original = sender.and_then(|s| {
            state::with_view(self.inner.id, &self.tab, |v| {
                if v.webview.as_raw() != s.as_raw()
                    || Some(v.runtime.view_epoch) != owner
                    || v.runtime.crashed
                    || v.runtime.document_guard.quarantined()
                {
                    return None;
                }
                Some(v.runtime.document_guard.development_origin.admits(
                    &parsed,
                    same.then_some(uri.as_str()),
                    class == ResourceClass::DocumentGet,
                ))
            })
            .flatten()
        });
        if !reserved && original == Some(true) {
            return Ok(());
        }
        deny(reason(reserved, original.is_some(), same), class)
    }
}

pub(super) fn attach(
    env: &ICoreWebView2Environment,
    view: &ICoreWebView2,
    inner: &Arc<PlatformInner>,
    tab: &str,
    events: &Observations,
    token: &mut i64,
) -> Result<(), BrowserError> {
    // This registration lives on this physical COM object. Avoid a strong
    // reference from the handler to its own view and an ownership cycle.
    let guard = Guard {
        env: env.clone(),
        inner: inner.clone(),
        tab: tab.to_string(),
        events: events.clone(),
        physical: view.as_raw() as usize,
    };
    let handler = WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
        guard.inspect(sender.as_ref(), args.as_ref())
    }));
    unsafe {
        view.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
            .and_then(|()| view.add_WebResourceRequested(&handler, token))
            .map_err(|_| BrowserError::unavailable("web-resource"))
    }
}
