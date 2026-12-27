//! Revalidate native window offers in Core before either creating a new
//! physical view or offering any external alternative.
use super::{BrowserService, Inner, validate_web_url};
use taomni_browser_routing::address_space::protected;

fn matches_offer(doc: Option<&str>, target: &url::Url) -> bool {
    !protected(target)
        || doc
            .and_then(|u| validate_web_url(u).ok())
            .is_some_and(|u| u.origin() == target.origin())
}

impl BrowserService {
    pub(super) fn reject_local_new_window(
        &self,
        inner: &mut Inner,
        tab: &str,
        owner: &str,
        raw: &str,
    ) -> bool {
        let Ok(dest) = validate_web_url(raw) else {
            return false;
        };
        let source = inner
            .session
            .locate_tab(tab)
            .and_then(|(g, t)| inner.session.groups[g].tabs[t].committed_url.as_deref());
        if matches_offer(source, &dest) {
            return false;
        }
        self.push_notice(
            inner,
            owner,
            Some(tab),
            "local-address-scope",
            Some("permission-local-address-scope"),
            None,
            None,
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_new_window_offer_cannot_authorize_another_local_origin_or_borrow_a_draft() {
        let local = validate_web_url("http://localhost:7331/resource").unwrap();
        assert!(!matches_offer(None, &local));
        assert!(!matches_offer(Some("https://docs.example.org"), &local));
        assert!(!matches_offer(Some("http://localhost:7332/source"), &local));
        assert!(matches_offer(Some("http://localhost:7331/source"), &local));
        assert!(matches_offer(
            None,
            &validate_web_url("https://docs.example.org").unwrap()
        ));
    }
}
