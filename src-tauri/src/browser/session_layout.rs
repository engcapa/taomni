//! Layout action handler for `browser_apply` (extracted from session_tabs).

use super::model::*;
use super::service::{BrowserService, Inner};
use super::session::*;
use super::session_ops::{ActionCtx, stale};
use super::session_tab_support::{apply_native_target, native_target};
use std::sync::Arc;
use tauri::AppHandle;

impl BrowserService {
    pub(crate) fn act_layout(
        self: &Arc<Self>,
        inner: &mut Inner,
        app: Option<&AppHandle>,
        ctx: &ActionCtx,
        action: &LayoutAction,
    ) -> Result<BrowserApplyResult, BrowserError> {
        if !action.rect.is_valid() {
            return Err(BrowserError::new(ErrorCode::PolicyDenied, false).detail("layout-rect"));
        }
        let driver = inner.driver.clone();
        let group = inner
            .session
            .group_mut(&ctx.group_id)
            .ok_or_else(|| stale("group"))?;
        let window = group.window_label.clone();
        let target = native_target(group, group.active_tab_id.as_deref()).map(str::to_owned);
        let next = LayoutState {
            rect: action.rect.clone(),
            visible: action.visible,
            seq: action.layout_seq,
        };
        let empty = BrowserRect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        };
        let applied = super::layout_delivery::deliver(
            &mut group.layout,
            next,
            empty,
            |layout| {
                if let Some(driver) = driver.as_ref() {
                    driver.set_window_layout(&window, layout.rect.clone(), layout.visible)?;
                    if layout.visible && !layout.rect.is_empty() {
                        apply_native_target(driver, &window, target.as_deref())?;
                    }
                } else if app.is_some() {
                    // The real IPC always supplies an app. Only the headless
                    // session harness has no physical driver by construction.
                    return Err(BrowserError::unavailable("layout-driver-unavailable"));
                }
                Ok(())
            },
            |closed| {
                if let Some(driver) = driver.as_ref() {
                    // Neither call by itself proves the OS hid a view. Suppress only
                    // this window, retain the rejection and never signal transfer-ready.
                    let _ = driver.hide_window_views(&window);
                    let _ = driver.set_window_layout(&window, closed.rect.clone(), false);
                }
            },
        )?;
        if !applied {
            return Ok(BrowserApplyResult::with_result(
                inner.session.revision,
                serde_json::json!({"applied":false}),
            ));
        }
        if std::env::var_os("TAOMNI_QA_DEBUG_BROWSER").is_some() {
            let layout = inner
                .session
                .group(&ctx.group_id)
                .and_then(|group| group.layout.clone());
            eprintln!(
                "[browser-debug] layout window={window} group={} visible={:?} rect={:?} targeting={}",
                ctx.group_id,
                layout.as_ref().map(|value| value.visible),
                layout.as_ref().map(|value| value.rect.clone()),
                inner.session.transfer_targeting(&window).is_some()
            );
        }
        if inner.session.transfer_targeting(&window).is_some() {
            self.maybe_commit_for_window(inner, app, &window);
        }
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "applied": true }),
        ))
    }
}
