//! Non-destructive `beforeunload` leave probing for Linux (review R02).
//!
//! `WebKitWebView::try_close()` asks the page's `onbeforeunload` guard without
//! destroying the widget (the owner handles `close`; we never destroy in the
//! probe). When the page requires confirmation, WebKit emits `script-dialog`
//! with `BeforeUnloadConfirm`; this module answers "Stay", remembers that the
//! tab is guarded and leaves the page untouched. Normal navigation and close
//! paths outside a probe keep WebKit's default handling.

use super::state::with_state;
use super::{PlatformDriver, run_on_main};
use crate::browser::driver::LeaveProtection;
use crate::browser::model::{BrowserError, ErrorCode};
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use webkit2gtk::{ScriptDialogType, WebView, WebViewExt};

thread_local! {
    static PROBES: RefCell<HashMap<String, Rc<ProbeState>>> = RefCell::new(HashMap::new());
}

#[derive(Default)]
struct ProbeState {
    probing: Cell<bool>,
    blocked: Cell<bool>,
}

/// Install the non-destructive leave-guard probe on one native view.
pub(super) fn connect_leave_probe(view: &WebView, tab_id: &str) {
    let state = Rc::new(ProbeState::default());
    PROBES.with(|map| {
        map.borrow_mut().insert(tab_id.to_string(), state.clone());
    });
    let probe = state;
    view.connect_script_dialog(move |_view, dialog| {
        if dialog.dialog_type() != ScriptDialogType::BeforeUnloadConfirm {
            return false;
        }
        if !probe.probing.get() {
            return false;
        }
        // Non-destructive probe: answer "Stay" and remember the guard. The
        // view is not closed, navigated, reloaded or hidden.
        dialog.confirm_set_confirmed(false);
        probe.blocked.set(true);
        true
    });
    let id = tab_id.to_string();
    view.connect_destroy(move |_| {
        PROBES.with(|map| {
            map.borrow_mut().remove(&id);
        });
    });
}

/// Sanitized `scheme://host[:port]` origin only; never path, query, userinfo
/// or credentials.
fn sanitize_origin(uri: &str) -> String {
    let Ok(parsed) = url::Url::parse(uri) else {
        return "page".to_string();
    };
    let Some(host) = parsed.host_str() else {
        return "page".to_string();
    };
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    match parsed.port() {
        Some(port) => format!("{}://{}:{}", parsed.scheme(), host, port),
        None => format!("{}://{}", parsed.scheme(), host),
    }
}

fn probe_unavailable() -> BrowserError {
    BrowserError::new(ErrorCode::Unavailable, false).detail("leave-probe-unsupported")
}

fn held_views_unavailable() -> BrowserError {
    BrowserError::new(ErrorCode::Unavailable, false).detail("held-views-unsupported")
}

impl PlatformDriver {
    /// Non-destructively probe the listed native views for active
    /// `beforeunload` guards; never closes, destroys, navigates, reloads or
    /// hides a view. Tabs without a native view are skipped.
    pub fn probe_leave(&self, tab_ids: &[String]) -> Result<Vec<LeaveProtection>, BrowserError> {
        if !self.inner.available {
            return Err(probe_unavailable());
        }
        let app = self.inner.app().ok_or_else(probe_unavailable)?;
        let inner = self.inner.clone();
        let ids: Vec<String> = tab_ids.to_vec();
        run_on_main(&app, move || {
            with_state(inner.id, |state| {
                let mut blocked = Vec::new();
                for id in &ids {
                    let Some(entry) = state.views.get(id) else {
                        continue;
                    };
                    let Some(probe) = PROBES.with(|map| map.borrow().get(id).cloned()) else {
                        continue;
                    };
                    probe.probing.set(true);
                    probe.blocked.set(false);
                    entry.view.try_close();
                    probe.probing.set(false);
                    if probe.blocked.get() {
                        let uri = entry.runtime.borrow().uri.clone();
                        blocked.push(LeaveProtection {
                            tab_id: id.clone(),
                            source: sanitize_origin(&uri),
                        });
                    }
                }
                blocked
            })
        })
    }

    /// Native views currently held by the Linux driver for the given tabs.
    pub fn held_views(&self, tab_ids: &[String]) -> Result<Vec<String>, BrowserError> {
        if !self.inner.available {
            return Err(held_views_unavailable());
        }
        let app = self.inner.app().ok_or_else(held_views_unavailable)?;
        let inner = self.inner.clone();
        let ids: Vec<String> = tab_ids.to_vec();
        run_on_main(&app, move || {
            with_state(inner.id, |state| {
                ids.iter()
                    .filter(|id| state.views.contains_key(*id))
                    .cloned()
                    .collect()
            })
        })
    }
}
