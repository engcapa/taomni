//! Wry disables inline preedit on Linux. Enable it for the focused live
//! off-screen browser input only, without changing terminal or editor policy.
use super::{DENIED, Value, WebviewWindow, WindowLease};
use std::sync::{Arc, atomic::Ordering};
use tauri::Manager;
use uuid::Uuid;
use webkit2gtk::{InputMethodContextExt, LoadEvent, WebView, WebViewExt};

// Only the main application document is queried. No page-provided argument
// enters this expression or the evaluation result.
const ACTIVE: &str = r#"(() => {
  const field = document.activeElement;
  return document.hasFocus() && !document.hidden && field instanceof HTMLTextAreaElement &&
    !field.readOnly && !field.disabled && field.getClientRects().length > 0 &&
    field.matches('[data-testid="bv2-workbench"] [data-testid="bv2-surface"] .tb-frame > textarea[data-testid="bv2-page-input"][data-bv2-preedit="active"]');
})()"#;

fn enable(view: &WebView, enabled: bool) {
    if let Some(context) = view.input_method_context() {
        context.set_enable_preedit(enabled);
    }
}

pub(super) fn sync(
    window: WebviewWindow,
    lease: WindowLease,
    instance: Uuid,
) -> Result<Value, &'static str> {
    let epoch = lease.preedit_epoch(instance)?;
    let serial = epoch.fetch_add(1, Ordering::AcqRel) + 1;
    if serial == 1 {
        // A reload or WebKit process loss may skip DOM blur and stream cleanup.
        let reload = epoch.clone();
        let crash = epoch.clone();
        window
            .with_webview(move |platform| {
                let view = platform.inner();
                view.connect_load_changed(move |view, event| {
                    if event == LoadEvent::Started {
                        reload.fetch_add(1, Ordering::AcqRel);
                        enable(view, false);
                    }
                });
                view.connect_web_process_terminated(move |view, _| {
                    crash.fetch_add(1, Ordering::AcqRel);
                    enable(view, false);
                });
            })
            .map_err(|_| DENIED)?;
    }
    let target = window.clone();
    let lease = Arc::new(lease);
    window
        .eval_with_callback(ACTIVE, move |value| {
            let epoch = epoch.clone();
            let lease = lease.clone();
            let current = target.clone();
            let _ = target.with_webview(move |platform| {
                // Check on the GTK thread, after both asynchronous hops. A late
                // positive result must never undo blur, disposal or replacement.
                if epoch.load(Ordering::Acquire) == serial && lease.live(&current.resources_table())
                {
                    enable(&platform.inner(), value == "true");
                }
            });
        })
        .map_err(|_| DENIED)?;
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::page::launch::Intent;
    use serde_json::json;
    use tauri::ResourceTable;

    #[test]
    fn sync_is_window_scoped_and_only_the_webview_can_supply_focus() {
        let mut first = ResourceTable::default();
        let lease = WindowLease::acquire(&mut first);
        let foreign = WindowLease::acquire(&mut ResourceTable::default());
        assert!(lease.preedit_epoch(Uuid::new_v4()).is_err());
        let instance = lease.page_window().unwrap();
        let mut request = json!({"intent":"syncPreedit","windowInstance":instance});
        assert!(serde_json::from_value::<Intent>(request.clone()).is_ok());
        request["enabled"] = json!(true);
        assert!(serde_json::from_value::<Intent>(request).is_err());
        assert!(foreign.preedit_epoch(instance).is_err());
        let pending = lease.preedit_epoch(instance).unwrap();
        let serial = pending.fetch_add(1, Ordering::AcqRel) + 1;
        let blur = WindowLease::acquire(&mut first)
            .preedit_epoch(instance)
            .unwrap();
        blur.fetch_add(1, Ordering::AcqRel);
        assert_ne!(pending.load(Ordering::Acquire), serial);
        assert!(!lease.live(&ResourceTable::default()));
    }
}
