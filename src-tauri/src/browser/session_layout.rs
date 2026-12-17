//! Layout action handler for `browser_apply` (extracted from session_tabs).

use super::model::*;
use super::service::{BrowserService, Inner};
use super::session::*;
use super::session_ops::{ActionCtx, stale};
use super::session_tabs::sync_visible_tab;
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
        let (window, active) = {
            let group = inner
                .session
                .group_mut(&ctx.group_id)
                .ok_or_else(|| stale("group"))?;
            apply_layout(group, action)?;
            (group.window_label.clone(), group.active_tab_id.clone())
        };
        let layout = inner
            .session
            .group(&ctx.group_id)
            .and_then(|group| group.layout.clone());
        if let (Some(driver), Some(layout)) = (inner.driver.clone(), layout) {
            let _ = driver.set_window_layout(&window, layout.rect.clone(), layout.visible);
            if layout.visible && !layout.rect.is_empty() {
                sync_visible_tab(inner, &window, &ctx.group_id, active.as_deref());
            }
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
