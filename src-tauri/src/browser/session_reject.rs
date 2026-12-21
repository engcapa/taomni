//! Token-conditional cleanup for rejected native documents.

use super::model::*;
use super::service::{BrowserService, Inner};
use super::session_tabs::sync_visible_tab;
use std::sync::Arc;

impl BrowserService {
    /// Token-matched cleanup is independent from Core state retirement: a
    /// stale rejection epoch still atomically destroys its own held view, but
    /// only the current epoch may mark the tab failed/retire its UI state.
    pub(crate) fn reject_document(
        self: &Arc<Self>,
        inner: &mut Inner,
        tab_id: &str,
        token: u64,
        mutate_state: bool,
    ) {
        let Some((group_index, tab_index)) = inner.session.locate_tab(tab_id) else {
            return;
        };
        if inner.session.groups[group_index].tabs[tab_index].kind != TabKind::Web {
            return;
        }
        // Verify and destroy in one native UI-thread operation, independently
        // of tab phase or error text. An old token only matches its own view.
        let transport = super::view_transport::inner_transport(self, inner);
        let mut stale_destroyed = false;
        match transport.destroy_rejected_view(tab_id, token) {
            Ok(true) => {
                stale_destroyed = !mutate_state;
            }
            Ok(false) => return,
            Err(_) => {
                // The adapter already hid/stopped the rejected document.
                // Never issue an unconditional destroy against a new view.
                tracing::warn!("Browser rejected document cleanup not confirmed");
                if !mutate_state {
                    return;
                }
            }
        }
        if !mutate_state {
            // Stale rejection cleaned up its own view; preserve the successor
            // request, error, history and UI state. If no successor native
            // view actually exists (or held_views cannot confirm one), clear
            // only the stale readiness bit so the next safe Navigate/Reload
            // goes through ensure/rebuild instead of calling a missing view.
            if stale_destroyed {
                let no_successor_view = transport
                    .held_views(&[tab_id.to_string()])
                    .map(|ids| !ids.iter().any(|id| id == tab_id))
                    .unwrap_or(true);
                if no_successor_view {
                    let tab = &mut inner.session.groups[group_index].tabs[tab_index];
                    tab.view_ready = false;
                }
            }
            return;
        }
        let group = &mut inner.session.groups[group_index];
        let tab = &mut group.tabs[tab_index];
        tab.phase = TabPhase::Failed;
        tab.error = Some(BrowserError::policy_denied("navigation-blocked"));
        tab.view_ready = false;
        // Retire this native view generation: any callback already queued from
        // the rejected/quarantined view is ignored until a fresh view/epoch.
        tab.retire_view_epoch();
        tab.title.clear();
        tab.nav_committed = false;
        tab.can_go_back = false;
        tab.can_go_forward = false;
        let window = group.window_label.clone();
        let group_id = group.id.clone();
        inner.session.bump();
        sync_visible_tab(inner, &window, &group_id, None);
        self.push_tab_event(inner, tab_id, &window);
        self.persist_checkpoint(inner, &window);
    }
}
