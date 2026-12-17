//! Placeholder ownership claim action (`tab.claim`, review T08).

use super::model::*;
use super::service::{BrowserService, Inner};
use super::session_ops::{ActionCtx, ensure_unlocked, locate_owned_tab};
use super::session_tab_support::push_tab_state;
use std::sync::Arc;

impl BrowserService {
    pub(crate) fn act_claim_tab(
        self: &Arc<Self>,
        inner: &mut Inner,
        ctx: &ActionCtx,
        tab_id: &str,
    ) -> Result<BrowserApplyResult, BrowserError> {
        let (group_index, tab_index) = locate_owned_tab(inner, &ctx.group_id, tab_id)?;
        ensure_unlocked(inner, tab_id)?;
        let changed = {
            let tab = &mut inner.session.groups[group_index].tabs[tab_index];
            let is_placeholder = tab.placeholder;
            if is_placeholder {
                tab.mark_user_owned();
            }
            is_placeholder
        };
        if changed {
            inner.session.bump();
            let window = ctx.window.clone();
            push_tab_state(self, inner, tab_id, &window, true);
            self.push_snapshot(inner, &window);
        }
        let revision = inner.session.revision;
        Ok(BrowserApplyResult::with_result(
            revision,
            serde_json::json!({ "claimed": changed }),
        ))
    }
}
