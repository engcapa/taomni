//! A native Back/Forward gesture may revisit a development origin only when
//! its exact current and destination history items were previously committed
//! as GETs by this physical WebView. The selection is one-shot and never
//! becomes an origin-wide grant for a page-originated action.

use super::super::{decide, history_selection::History};
use objc2::rc::Retained;
use objc2_web_kit::{WKBackForwardListItem, WKWebView};
use taomni_browser_routing::address_space::DevelopmentOrigin;

struct Item(Retained<WKBackForwardListItem>);

impl PartialEq for Item {
    fn eq(&self, other: &Self) -> bool {
        // Retain the actual native object; neither equivalent URLs nor reused
        // addresses after deallocation can identify a history item.
        std::ptr::eq(&*self.0, &*other.0)
    }
}
impl Eq for Item {}

impl Item {
    fn url(&self) -> Option<String> {
        let raw = unsafe { self.0.URL().absoluteString() }?.to_string();
        decide::validate_target_url(&raw).ok()
    }
}

pub(super) struct MoveTarget {
    current: Option<Item>,
    destination: Item,
    pub url: String,
}

impl MoveTarget {
    pub(super) fn from_webview(view: &WKWebView, back: bool) -> Option<Self> {
        let list = unsafe { view.backForwardList() };
        let destination = Item(unsafe {
            if back {
                list.backItem()
            } else {
                list.forwardItem()
            }
        }?);
        Some(Self {
            current: unsafe { list.currentItem() }.map(Item),
            url: destination.url()?,
            destination,
        })
    }

    pub(super) fn item(&self) -> &WKBackForwardListItem {
        &self.destination.0
    }
}

#[derive(Default)]
struct ExactGet(Option<(u64, String)>);

impl ExactGet {
    fn started(&mut self, id: u64, url: &str, method: Option<&str>) {
        self.0 = (method == Some("GET")).then(|| (id, url.to_owned()));
    }

    fn redirected(&mut self, id: u64) {
        if self.0.as_ref().is_some_and(|(current, _)| *current == id) {
            self.0 = None;
        }
    }

    fn committed_method(&self, id: u64, url: &str) -> Option<&'static str> {
        self.0
            .as_ref()
            .is_some_and(|(current, target)| *current == id && target == url)
            .then_some("GET")
    }
}

#[derive(Default)]
pub(super) struct ViewHistory {
    proof: History<Item>,
    request: ExactGet,
}

impl ViewHistory {
    pub(super) fn clear_selection(&mut self) {
        self.proof.clear_selection();
    }

    pub(super) fn started(&mut self, id: u64, url: &str, method: Option<&str>) {
        self.clear_selection();
        self.request.started(id, url, method);
    }

    pub(super) fn redirected(&mut self, id: u64) {
        self.clear_selection();
        self.request.redirected(id);
    }

    pub(super) fn committed(&mut self, view: &WKWebView, id: u64, url: &str) {
        let Some(item) = (unsafe { view.backForwardList().currentItem() }).map(Item) else {
            return;
        };
        if item.url().as_deref() == Some(url) {
            self.proof
                .commit(item, url, self.request.committed_method(id, url));
        }
    }

    pub(super) fn select(&mut self, epoch: u64, current_url: &str, target: &MoveTarget) {
        self.clear_selection();
        let Some(current) = target.current.as_ref() else {
            return;
        };
        if current.url().as_deref() == Some(current_url) {
            self.proof.select(
                epoch,
                (current, current_url),
                (&target.destination, &target.url),
            );
        }
    }

    pub(super) fn take_scope(
        &mut self,
        live: &DevelopmentOrigin,
        epoch: u64,
        url: &str,
        history_get: bool,
    ) -> Option<DevelopmentOrigin> {
        let source = self.proof.take_source(epoch, url, history_get)?;
        live.selected_history(&source, url)
    }
}

#[cfg(test)]
mod tests {
    use super::ExactGet;

    #[test]
    fn only_the_original_get_with_matching_identity_and_uri_is_recorded() {
        let mut evidence = ExactGet::default();
        evidence.started(1, "https://example.test/a", Some("GET"));
        assert_eq!(
            evidence.committed_method(1, "https://example.test/a"),
            Some("GET")
        );
        assert_eq!(evidence.committed_method(2, "https://example.test/a"), None);
        assert_eq!(evidence.committed_method(1, "https://example.test/b"), None);
        evidence.redirected(9);
        assert_eq!(
            evidence.committed_method(1, "https://example.test/a"),
            Some("GET")
        );
        evidence.redirected(1);
        assert_eq!(evidence.committed_method(1, "https://example.test/a"), None);
        for method in [Some("POST"), None] {
            evidence.started(2, "https://example.test/b", method);
            assert_eq!(evidence.committed_method(2, "https://example.test/b"), None);
        }
    }
}
