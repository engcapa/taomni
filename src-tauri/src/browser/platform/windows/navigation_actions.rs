//! User-requested native back/forward/reload, retaining the original view guards.
//! QA diagnostics contain only fixed action and stage names; never a URL, tab,
//! identity, navigation header, request body, error string or credential.
use super::{PlatformInner, state};
use crate::browser::model::BrowserError;
use windows::core::Interface;

#[derive(Debug)]
enum Stage {
    Requested,
    AvailabilityUnknown,
    Unavailable,
    NativeCallFailed,
    Submitted,
}

fn trace(inner: &PlatformInner, action: &str, stage: Stage) {
    let name = match action {
        "back" => "back",
        "forward" => "forward",
        _ => return,
    };
    if inner
        .app()
        .is_some_and(|app| app.config().identifier == crate::QA_APP_ID)
    {
        log::info!(target: "taomni::qa::browser_history", "native history action: {name} {stage:?}");
    }
}

pub(super) fn navigation_action_main(
    inner: &std::sync::Arc<PlatformInner>,
    tab: &str,
    action: &'static str,
) -> Result<(), BrowserError> {
    trace(inner, action, Stage::Requested);
    let webview = state::with_view(inner.id, tab, |entry| {
        if entry.runtime.crashed {
            return Err(
                BrowserError::new(crate::browser::model::ErrorCode::EngineCrashed, true)
                    .detail("crashed"),
            );
        }
        if entry.runtime.document_guard.quarantined() {
            return Err(
                BrowserError::new(crate::browser::model::ErrorCode::Unavailable, true)
                    .detail("view-quarantined"),
            );
        }
        entry.runtime.document_guard.prepare_web();
        Ok(entry.webview.clone())
    });
    let webview = webview.ok_or_else(|| super::not_found("tab"))??;
    if action == "back" || action == "forward" {
        let mut available = windows::core::BOOL::default();
        let ok = unsafe {
            if action == "back" {
                webview.CanGoBack(&mut available)
            } else {
                webview.CanGoForward(&mut available)
            }
        };
        if ok.is_err() || !available.as_bool() {
            trace(
                inner,
                action,
                if ok.is_err() {
                    Stage::AvailabilityUnknown
                } else {
                    Stage::Unavailable
                },
            );
            return Ok(());
        }
    }
    let previous = state::with_view(inner.id, tab, |entry| {
        if entry.runtime.crashed
            || entry.runtime.document_guard.quarantined()
            || entry.webview.as_raw() != webview.as_raw()
        {
            return None;
        }
        let epoch = entry.runtime.view_epoch;
        entry
            .runtime
            .navigation
            .begin_action(epoch)
            .map(|previous| (epoch, previous))
    })
    .flatten();
    let result = unsafe {
        match action {
            "back" => webview.GoBack(),
            "forward" => webview.GoForward(),
            "reload" => webview.Reload(),
            _ => Ok(()),
        }
    };
    if result.is_err() {
        trace(inner, action, Stage::NativeCallFailed);
        if let Some((epoch, previous)) = previous {
            state::with_view(inner.id, tab, |entry| {
                if entry.webview.as_raw() == webview.as_raw() {
                    entry.runtime.navigation.restore_action(epoch, previous);
                }
            });
        }
        return Err(BrowserError::unavailable("navigation"));
    }
    trace(inner, action, Stage::Submitted);
    Ok(())
}
