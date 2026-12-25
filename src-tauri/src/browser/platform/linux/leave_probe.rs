//! Non-destructive `beforeunload` leave probing for Linux (review R02/S02).
//!
//! `WebKitWebView::try_close()` asks the page's `onbeforeunload` guard without
//! destroying the widget. WebKitGTK answers asynchronously: when the page has
//! no guard it emits the `close` signal; when a guard exists it emits
//! `script-dialog(BeforeUnloadConfirm)` on the GTK main loop. This module binds
//! each pending probe to the operation's probe id, tab id, view instance and
//! navigation URI, answers "Stay" for guarded pages, and waits for the reply
//! on the caller's worker thread so the GTK main loop stays responsive. A
//! delayed reply, missing view, navigation during the probe or timeout is
//! reported as `Unknown` — never as allowed.

use super::state::with_state;
use super::{PlatformDriver, run_on_main};
use crate::browser::driver::{LeaveProbeOutcome, LeaveProtection};
use crate::browser::model::{BrowserError, ErrorCode};
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};
use webkit2gtk::glib::prelude::*;
use webkit2gtk::{ScriptDialogType, WebView, WebViewExt};

/// Upper bound for one probe round. A delayed or missing reply is `Unknown`;
/// Core turns that into an explicit impact confirmation, never silent consent.
const LEAVE_PROBE_TIMEOUT: Duration = Duration::from_millis(1500);

thread_local! {
    static PROBES: RefCell<HashMap<String, Rc<ProbeState>>> = RefCell::new(HashMap::new());
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReplyKind {
    Allowed,
    Blocked,
    Unknown,
}

struct ProbeReply {
    tab_id: String,
    probe_id: u64,
    kind: ReplyKind,
    uri: String,
}

struct PendingProbe {
    probe_id: u64,
    view_ptr: usize,
    uri: String,
    reply: Sender<ProbeReply>,
}

struct ProbeState {
    tab_id: String,
    view_ptr: usize,
    next_probe_id: Cell<u64>,
    pending: RefCell<Option<PendingProbe>>,
}

fn send_reply(pending: PendingProbe, tab_id: &str, kind: ReplyKind, uri: String) {
    let _ = pending.reply.send(ProbeReply {
        tab_id: tab_id.to_string(),
        probe_id: pending.probe_id,
        kind,
        uri,
    });
}

/// Install the non-destructive leave-guard probe on one native view instance.
pub(super) fn connect_leave_probe(view: &WebView, tab_id: &str) {
    let state = Rc::new(ProbeState {
        tab_id: tab_id.to_string(),
        view_ptr: view.as_ptr() as usize,
        next_probe_id: Cell::new(0),
        pending: RefCell::new(None),
    });
    PROBES.with(|map| {
        map.borrow_mut().insert(tab_id.to_string(), state.clone());
    });
    let probe = state.clone();
    view.connect_script_dialog(move |view, dialog| {
        if dialog.dialog_type() != ScriptDialogType::BeforeUnloadConfirm {
            return false;
        }
        let pending = probe.pending.borrow_mut().take();
        let Some(pending) = pending else {
            return false;
        };
        // Non-destructive probe: answer "Stay" and remember the guard. The
        // view is not closed, navigated, reloaded or hidden.
        dialog.confirm_set_confirmed(false);
        let current = view.uri().map(|uri| uri.to_string()).unwrap_or_default();
        let kind = if view.as_ptr() as usize == pending.view_ptr && current == pending.uri {
            ReplyKind::Blocked
        } else {
            ReplyKind::Unknown
        };
        send_reply(pending, &probe.tab_id, kind, current);
        true
    });
    let close_probe = state.clone();
    view.connect_close(move |view| {
        let pending = close_probe.pending.borrow_mut().take();
        let Some(pending) = pending else {
            return;
        };
        // The `close` signal is emitted only after WebKit's async TryClose
        // reply allowed the close (or when the page has no guard). Accept it
        // only for the exact view instance and unchanged navigation; a
        // navigation/load in flight or a replaced view is `Unknown`.
        let current = view.uri().map(|uri| uri.to_string()).unwrap_or_default();
        let still_loading = view.is_loading();
        let kind = if view.as_ptr() as usize == pending.view_ptr
            && current == pending.uri
            && !still_loading
        {
            ReplyKind::Allowed
        } else {
            ReplyKind::Unknown
        };
        send_reply(pending, &close_probe.tab_id, kind, current);
    });
    let id = tab_id.to_string();
    let view_ptr = state.view_ptr;
    view.connect_destroy(move |_| {
        let removed = PROBES.with(|map| {
            let mut map = map.borrow_mut();
            match map.get(&id) {
                Some(current) if current.view_ptr == view_ptr => map.remove(&id),
                _ => None,
            }
        });
        if let Some(state) = removed {
            if let Some(pending) = state.pending.borrow_mut().take() {
                send_reply(pending, &id, ReplyKind::Unknown, String::new());
            }
        }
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

struct DispatchedProbe {
    tab_id: String,
    probe_id: Option<u64>,
    uri: String,
}

impl PlatformDriver {
    /// Non-destructively probe the listed native views for active
    /// `beforeunload` guards; never closes, destroys, navigates, reloads or
    /// hides a view. Tabs without a native view, with a pending earlier probe,
    /// or whose async reply does not arrive before the timeout are `Unknown`.
    pub fn probe_leave_outcome(
        &self,
        tab_ids: &[String],
    ) -> Result<LeaveProbeOutcome, BrowserError> {
        if !self.inner.available {
            return Err(probe_unavailable());
        }
        let app = self.inner.app().ok_or_else(probe_unavailable)?;
        let inner = self.inner.clone();
        let ids: Vec<String> = tab_ids.to_vec();
        let (tx, rx) = channel::<ProbeReply>();
        // Dispatch on the GTK main thread only: register pending probes and call
        // `try_close()`, which may answer synchronously or schedule a signal
        // dialog on the main loop. Never wait for replies while holding it.
        let dispatched: Vec<DispatchedProbe> = run_on_main(&app, move || {
            with_state(inner.id, |state| {
                let mut out = Vec::with_capacity(ids.len());
                for id in &ids {
                    let Some(entry) = state.views.get(id) else {
                        out.push(DispatchedProbe {
                            tab_id: id.clone(),
                            probe_id: None,
                            uri: String::new(),
                        });
                        continue;
                    };
                    let Some(probe) = PROBES.with(|map| map.borrow().get(id).cloned()) else {
                        out.push(DispatchedProbe {
                            tab_id: id.clone(),
                            probe_id: None,
                            uri: String::new(),
                        });
                        continue;
                    };
                    // An unresolved earlier probe makes attribution ambiguous.
                    if probe.pending.borrow().is_some() {
                        out.push(DispatchedProbe {
                            tab_id: id.clone(),
                            probe_id: None,
                            uri: String::new(),
                        });
                        continue;
                    }
                    let (uri, crashed) = {
                        let runtime = entry.runtime.borrow();
                        (runtime.uri.clone(), runtime.crashed)
                    };
                    if uri.is_empty() || crashed {
                        out.push(DispatchedProbe {
                            tab_id: id.clone(),
                            probe_id: None,
                            uri,
                        });
                        continue;
                    }
                    let probe_id = probe.next_probe_id.get() + 1;
                    probe.next_probe_id.set(probe_id);
                    *probe.pending.borrow_mut() = Some(PendingProbe {
                        probe_id,
                        view_ptr: entry.view.as_ptr() as usize,
                        uri: uri.clone(),
                        reply: tx.clone(),
                    });
                    entry.view.try_close();
                    out.push(DispatchedProbe {
                        tab_id: id.clone(),
                        probe_id: Some(probe_id),
                        uri,
                    });
                }
                out
            })
        })?;
        let deadline = Instant::now() + LEAVE_PROBE_TIMEOUT;
        let mut outcomes: HashMap<String, (ReplyKind, String)> = HashMap::new();
        for item in &dispatched {
            if item.probe_id.is_none() {
                outcomes.insert(item.tab_id.clone(), (ReplyKind::Unknown, item.uri.clone()));
            }
        }
        let awaiting = dispatched
            .iter()
            .filter(|item| item.probe_id.is_some())
            .count();
        let mut resolved = 0usize;
        while resolved < awaiting {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let Ok(reply) = rx.recv_timeout(deadline - now) else {
                break;
            };
            let matches = dispatched
                .iter()
                .any(|item| item.tab_id == reply.tab_id && item.probe_id == Some(reply.probe_id));
            if !matches || outcomes.contains_key(&reply.tab_id) {
                continue;
            }
            outcomes.insert(reply.tab_id.clone(), (reply.kind, reply.uri));
            resolved += 1;
        }
        for item in &dispatched {
            outcomes
                .entry(item.tab_id.clone())
                .or_insert_with(|| (ReplyKind::Unknown, item.uri.clone()));
        }

        let mut blocked = Vec::new();
        let mut unknown_ids = Vec::new();
        for item in &dispatched {
            match outcomes
                .get(&item.tab_id)
                .map(|(kind, uri)| (*kind, uri.as_str()))
            {
                Some((ReplyKind::Blocked, uri)) => blocked.push(LeaveProtection {
                    tab_id: item.tab_id.clone(),
                    source: sanitize_origin(uri),
                }),
                Some((ReplyKind::Allowed, _)) => {}
                _ => unknown_ids.push(item.tab_id.clone()),
            }
        }
        if !unknown_ids.is_empty() {
            // Mixed blocked + unknown: every loaded page needs explicit
            // confirmation because the platform could not verify all of them.
            let mut all: Vec<String> = blocked.iter().map(|item| item.tab_id.clone()).collect();
            all.extend(unknown_ids);
            all.sort();
            all.dedup();
            return Ok(LeaveProbeOutcome::Unknown { tab_ids: all });
        }
        if blocked.is_empty() {
            Ok(LeaveProbeOutcome::Allowed)
        } else {
            Ok(LeaveProbeOutcome::NeedsConfirm(blocked))
        }
    }

    /// Backwards-compatible wrapper: unverifiable probes report an error so
    /// callers never mistake `Unknown` for "allowed".
    #[allow(dead_code)]
    pub fn probe_leave(&self, tab_ids: &[String]) -> Result<Vec<LeaveProtection>, BrowserError> {
        match self.probe_leave_outcome(tab_ids)? {
            LeaveProbeOutcome::Allowed => Ok(Vec::new()),
            LeaveProbeOutcome::NeedsConfirm(items) => Ok(items),
            LeaveProbeOutcome::Unknown { .. } => {
                Err(BrowserError::new(ErrorCode::Unavailable, false).detail("leave-probe-unknown"))
            }
        }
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
