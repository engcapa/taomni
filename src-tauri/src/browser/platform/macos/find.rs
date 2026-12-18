//! Native page search. WebKit exposes matchFound, without a result count.
use super::{BrowserError, DriverEvent, PlatformInner, not_found, state};
use block2::RcBlock;
use objc2_foundation::{MainThreadMarker, NSString};
use objc2_web_kit::{WKFindConfiguration, WKFindResult};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;

pub(super) fn run(
    inner: Arc<PlatformInner>,
    tab: String,
    query: String,
    forward: bool,
) -> Result<(), BrowserError> {
    let mtm = MainThreadMarker::new().ok_or_else(|| BrowserError::unavailable("main-thread"))?;
    let request = Rc::new(());
    let view = state::with_view(inner.id, &tab, |entry| {
        entry.runtime.find_request = Some(request.clone());
        entry.webview.clone()
    })
    .ok_or_else(|| not_found("tab"))?;
    let text = NSString::from_str(&query);
    let config = unsafe { WKFindConfiguration::new(mtm) };
    let callback = RcBlock::new(move |result: NonNull<WKFindResult>| {
        // Completion runs on the main thread. A later search, clear, navigation
        // or replacement view invalidates this result, even for identical text.
        let current = state::with_view(inner.id, &tab, |entry| {
            !entry.runtime.crashed
                && entry
                    .runtime
                    .find_request
                    .as_ref()
                    .is_some_and(|active| Rc::ptr_eq(active, &request))
        });
        if current != Some(true) {
            return;
        }
        let found = !query.is_empty() && unsafe { result.as_ref().matchFound() };
        inner.emit(DriverEvent::FindResult {
            tab_id: tab.clone(),
            query: query.clone(),
            matches: if found { -1 } else { 0 },
            current: i32::from(found),
            failed: false,
        });
    });
    unsafe {
        config.setBackwards(!forward);
        config.setCaseSensitive(false);
        config.setWraps(true);
        view.findString_withConfiguration_completionHandler(&text, Some(&config), &callback);
    }
    Ok(())
}
