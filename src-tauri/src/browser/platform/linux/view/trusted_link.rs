//! The create callback lacks Fetch Metadata. Only the private WebKit extension
//! can consume a top-level anchor click and request an opener-free Core GET.
//! We never pair an observation with a later WebKit navigation or create.
use super::super::PlatformInner;
use super::super::state::{ViewRuntime, emit_view_event, live_document_epoch};
use crate::browser::driver::DriverEvent;
use crate::browser::platform::decide::{
    self, NavigationVerdict, NewWindowAction, NewWindowVerdict, WindowNavType,
};
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use taomni_browser_routing::address_space::{DevelopmentOrigin, Space, target};
use webkit2gtk::*;

fn allowed(grant: &DevelopmentOrigin, source: &str, href: &str) -> bool {
    let Ok(url) = url::Url::parse(href) else {
        return false;
    };
    target(&url) == Space::Loopback
        && grant.matches_committed_origin(&url)
        && url.origin().ascii_serialization() == source
        && decide::scoped_navigation(href, Some(grant), Some(source), false)
            == NavigationVerdict::Allow
}

pub(super) fn connect(
    view: &WebView,
    inner: &Arc<PlatformInner>,
    tab: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    retired: &Rc<Cell<bool>>,
) {
    let binding = Rc::new(RefCell::new(None));
    let current = binding.clone();
    let state = runtime.clone();
    let gone = retired.clone();
    view.connect_load_changed(move |view, event| {
        if matches!(event, LoadEvent::Started | LoadEvent::Committed) {
            current.borrow_mut().take();
        }
        if event != LoadEvent::Committed {
            return;
        }
        let Some(epoch) = live_document_epoch(&state, &gone) else {
            return;
        };
        let Some(uri) = view.uri() else { return };
        let Ok(url) = url::Url::parse(&uri) else {
            return;
        };
        if !allowed(
            &state.borrow().document_guard.development_origin,
            &url.origin().ascii_serialization(),
            &uri,
        ) {
            return;
        }
        let token = uuid::Uuid::new_v4().to_string();
        let params = (uri.as_str(), token.as_str()).to_variant();
        current.replace(Some((view.page_id(), epoch, token)));
        view.send_message_to_page(
            &UserMessage::new("tao-bind-document", Some(&params)),
            None::<&gtk::gio::Cancellable>,
            |_| {},
        );
    });

    let inner = inner.clone();
    let tab = tab.to_owned();
    let runtime = runtime.clone();
    let retired = retired.clone();
    view.connect_user_message_received(move |view, message| {
        let save = match message.name().as_deref() {
            Some("tao-save-link") => true,
            Some("tao-open-link") => false,
            _ => return false,
        };
        let Some((token, source, href)) = message
            .parameters()
            .and_then(|p| p.get::<(String, String, String)>())
        else {
            return true;
        };
        let Some(epoch) = live_document_epoch(&runtime, &retired) else {
            return true;
        };
        if binding.borrow().as_ref() != Some(&(view.page_id(), epoch, token))
            || inner.admit_sandbox().is_err()
            || !allowed(
                &runtime.borrow().document_guard.development_origin,
                &source,
                &href,
            )
        {
            return true;
        }
        if save {
            super::anonymous_save::start(view, &inner, &tab, href);
            return true;
        }
        if let NewWindowVerdict::Request {
            url,
            method,
            user_gesture,
        } = decide::classify_new_window(&NewWindowAction {
            uri: href,
            method: "GET".into(),
            user_gesture: true,
            is_redirect: false,
            nav_type: WindowNavType::Link,
        }) {
            emit_view_event(
                &inner,
                epoch,
                DriverEvent::NewWindowRequest {
                    tab_id: tab.clone(),
                    url,
                    method,
                    user_gesture,
                    opener: false,
                },
            );
        }
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_same_origin_of_both_the_event_and_committed_grant() {
        let mut grant = DevelopmentOrigin::default();
        let source = "http://127.0.0.1:9001";
        let href = "http://127.0.0.1:9001/path?q=1#frag";
        grant.issue(source);
        assert!(!allowed(&grant, source, href));
        grant.committed(source);
        assert!(allowed(&grant, source, href));
        for invalid in [
            "null",
            "",
            "http://localhost:9001",
            "https://127.0.0.1:9001",
            "http://127.0.0.1:9002",
        ] {
            assert!(!allowed(&grant, invalid, href));
            assert!(!allowed(&grant, source, invalid));
        }
        assert!(!allowed(&grant, source, "http://user@127.0.0.1:9001/"));
        grant.issue(href);
        assert!(!allowed(&grant, source, href));
    }
}
