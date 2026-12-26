//! WebKitGTK prepares Fetch Metadata after navigation policy. Only defer
//! requests within an already committed loopback origin, and only after the
//! same live page confirms its cancellable send-request guard is armed.

use super::state::{ViewRuntime, live_epoch};
use crate::browser::platform::decide::{self, NavigationVerdict};
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use taomni_browser_routing::address_space::{DevelopmentOrigin, Space, target};
use webkit2gtk::{
    PolicyDecision, PolicyDecisionExt, UserMessage, UserMessageExt, WebContext, WebContextExt,
    WebView, WebViewExt,
};

pub(super) fn install(context: &WebContext) -> Option<tempfile::TempDir> {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .ok()?;
    let library = dir.path().join("fetch_guard.so");
    std::fs::write(
        library,
        include_bytes!(concat!(env!("OUT_DIR"), "/fetch_guard.so")),
    )
    .ok()?;
    context.set_web_extensions_directory(dir.path().to_str()?);
    Some(dir)
}

fn committed_loopback(grant: &DevelopmentOrigin, uri: &str) -> bool {
    let Ok(url) = url::Url::parse(uri) else {
        return false;
    };
    target(&url) == Space::Loopback
        && matches!(
            decide::classify_navigation_url(uri),
            NavigationVerdict::Allow
        )
        && grant.matches_committed_origin(&url)
}

pub(super) fn defer(
    view: &WebView,
    decision: &PolicyDecision,
    runtime: &Rc<RefCell<ViewRuntime>>,
    retired: &Rc<Cell<bool>>,
    epoch: u64,
    uri: &str,
    explicit: bool,
) -> bool {
    if explicit {
        if !runtime.borrow().guard_requested
            || !url::Url::parse(uri).is_ok_and(|url| target(&url) == Space::Loopback)
        {
            return false;
        }
    } else if !committed_loopback(&runtime.borrow().document_guard.development_origin, uri) {
        return false;
    }
    runtime.borrow_mut().guard_requested = true;
    let name = if explicit {
        "tao-explicit-get"
    } else {
        "tao-check-origin"
    };
    let message = UserMessage::new(name, Some(&uri.to_variant()));
    let decision = decision.clone();
    let runtime = runtime.clone();
    let retired = retired.clone();
    let page = view.page_id();
    let weak = view.downgrade();
    let uri = uri.to_owned();
    view.send_message_to_page(&message, None::<&gtk::gio::Cancellable>, move |reply| {
        let ready = reply.is_ok_and(|msg| msg.name().as_deref() == Some("tao-guard-ready"));
        // A missing extension cannot authorize anything new. A Core GET
        // independently admitted before this call still works without it.
        if live_epoch(&runtime, &retired) == Some(epoch)
            && weak.upgrade().is_some_and(|v| v.page_id() == page)
            && (explicit
                || (ready
                    && committed_loopback(
                        &runtime.borrow().document_guard.development_origin,
                        &uri,
                    )))
        {
            decision.use_();
        } else {
            decision.ignore();
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exact_committed_loopback_can_wait_for_the_native_check() {
        let mut grant = DevelopmentOrigin::default();
        let root = "http://127.0.0.1:38121/";
        let child = "http://127.0.0.1:38121/frame";
        grant.issue(root);
        assert!(!committed_loopback(&grant, child));
        grant.committed(root);
        assert!(committed_loopback(&grant, child));
        assert!(!grant.admits(&url::Url::parse(child).unwrap(), None, false));
        for other in [
            "https://127.0.0.1:38121/frame",
            "http://localhost:38121/frame",
            "http://127.0.0.1:38122/frame",
            "http://user@127.0.0.1:38121/frame",
        ] {
            assert!(!committed_loopback(&grant, other));
        }
        grant.issue(child);
        assert!(!committed_loopback(&grant, child));
        let local = "http://192.168.0.8:38121/";
        grant.issue(local);
        grant.committed(local);
        assert!(!committed_loopback(&grant, local));
    }
}
