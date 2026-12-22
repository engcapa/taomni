//! Directed event outbox, snapshot building and delivery.

use super::*;
use tauri::{Emitter, Manager};

impl BrowserService {
    // ── Event outbox ───────────────────────────────────────────────────────

    pub(crate) fn push_snapshot(&self, inner: &mut Inner, window: &str) {
        if window.is_empty() {
            return;
        }
        inner.outbox.push(EmitJob::Snapshot {
            window: window.to_string(),
        });
    }

    pub(crate) fn push_snapshots_for_leases(&self, inner: &mut Inner) {
        let mut windows: Vec<String> = inner
            .session
            .leases
            .iter()
            .map(|lease| lease.window_label.clone())
            .collect();
        windows.sort();
        windows.dedup();
        for window in windows {
            self.push_snapshot(inner, &window);
        }
    }

    pub(crate) fn push_change(
        &self,
        inner: &mut Inner,
        window: &str,
        kind: &str,
        tab_id: Option<&str>,
        nav_id: Option<u64>,
        delta: serde_json::Value,
    ) {
        if window.is_empty() {
            return;
        }
        let change = self.make_change(inner, window, kind, tab_id, nav_id, delta);
        inner.outbox.push(EmitJob::Change {
            window: window.to_string(),
            change,
        });
    }

    pub(crate) fn make_change(
        &self,
        inner: &Inner,
        window: &str,
        kind: &str,
        tab_id: Option<&str>,
        nav_id: Option<u64>,
        delta: serde_json::Value,
    ) -> BrowserChange {
        let group_id = inner
            .session
            .active_lease_for(window)
            .map(|lease| lease.group_id.clone())
            .or_else(|| {
                inner
                    .session
                    .group_for_window(window)
                    .map(|group| group.id.clone())
            })
            .unwrap_or_default();
        BrowserChange {
            epoch: inner.session.epoch,
            group_id,
            revision: inner.session.revision,
            tab_id: tab_id.map(str::to_string),
            nav_id,
            kind: kind.to_string(),
            delta,
        }
    }

    pub(crate) fn push_tab_event(&self, inner: &mut Inner, tab_id: &str, window: &str) {
        let Some((group_index, tab_index)) = inner.session.locate_tab(tab_id) else {
            return;
        };
        let group = &inner.session.groups[group_index];
        let tab = &group.tabs[tab_index];
        let window = if window.is_empty() {
            group.window_label.clone()
        } else {
            window.to_string()
        };
        let delta = match serde_json::to_value(tab.to_snapshot(tab_index)) {
            Ok(value) => value,
            Err(_) => return,
        };
        let nav_id = Some(tab.nav_id);
        self.push_change(inner, &window, "tab", Some(tab_id), nav_id, delta);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_notice(
        &self,
        inner: &mut Inner,
        window: &str,
        tab_id: Option<&str>,
        code: &str,
        detail_id: Option<&str>,
        action: Option<&str>,
        url: Option<&str>,
    ) {
        let notice = NoticeDelta {
            tab_id: tab_id.map(str::to_string),
            code: code.to_string(),
            detail_id: detail_id.map(str::to_string),
            action: action.map(str::to_string),
            url: url.map(str::to_string),
        };
        self.push_notice_delta(inner, window, notice);
    }

    pub(crate) fn push_notice_delta(&self, inner: &mut Inner, window: &str, notice: NoticeDelta) {
        let window = if window.is_empty() {
            MAIN_WINDOW
        } else {
            window
        };
        let delta = serde_json::to_value(&notice).unwrap_or(serde_json::Value::Null);
        let tab_id = notice.tab_id.clone();
        self.push_change(inner, window, "notice", tab_id.as_deref(), None, delta);
    }

    pub(crate) fn push_open_request(
        &self,
        inner: &mut Inner,
        window: &str,
        event: OpenRequestEvent,
    ) {
        inner.outbox.push(EmitJob::OpenRequest {
            window: window.to_string(),
            event,
        });
    }

    pub(crate) fn push_command(&self, inner: &mut Inner, window: &str, event: CommandEvent) {
        inner.outbox.push(EmitJob::Command {
            window: window.to_string(),
            event,
        });
    }

    /// Build the full snapshot for one window's active group.
    pub(crate) fn build_snapshot(&self, window: &str) -> Option<BrowserSnapshot> {
        let (group, revision, pending_restore, download) = {
            let inner = self.lock();
            let group = inner
                .session
                .active_lease_for(window)
                .and_then(|lease| inner.session.group(&lease.group_id))
                .or_else(|| inner.session.group_for_window(window))?;
            let pending_restore = inner
                .pending
                .as_ref()
                .map(|pending| PendingRestoreSnapshot {
                    generation: pending.generation,
                    entries: pending.entries.clone(),
                    prompt_dismissed: inner.prompt_dismissed,
                    total_restorable: pending.restorable_count(),
                });
            (
                group.to_snapshot(),
                inner.session.revision,
                pending_restore,
                inner.download.clone(),
            )
        };
        let (downloads, offers, decisions) = match download {
            Some(manager) => manager.snapshot_for_window(window),
            None => (Vec::new(), Vec::new(), Vec::new()),
        };
        Some(BrowserSnapshot {
            revision,
            group,
            pending_restore,
            downloads,
            offers,
            decisions,
        })
    }

    pub(crate) fn build_snapshot_event(&self, window: &str) -> Option<BrowserChange> {
        let (epoch, group_id) = {
            let inner = self.lock();
            let group_id = inner
                .session
                .active_lease_for(window)
                .map(|lease| lease.group_id.clone())
                .or_else(|| {
                    inner
                        .session
                        .group_for_window(window)
                        .map(|group| group.id.clone())
                })
                .unwrap_or_default();
            (inner.session.epoch, group_id)
        };
        let snapshot = self.build_snapshot(window)?;
        let revision = snapshot.revision;
        Some(BrowserChange {
            epoch,
            group_id,
            revision,
            tab_id: None,
            nav_id: None,
            kind: "snapshot".into(),
            delta: serde_json::to_value(snapshot).ok()?,
        })
    }

    /// Deliver every queued event outside the state lock using directed
    /// `emit_to` calls. Nothing is ever broadcast to other windows.
    pub(crate) fn flush(&self) {
        let Some(app) = self.app.get().cloned() else {
            self.flush_without_app();
            return;
        };
        loop {
            let jobs = {
                let mut inner = self.lock();
                if inner.outbox.is_empty() {
                    return;
                }
                std::mem::take(&mut inner.outbox)
            };
            for job in jobs {
                let recipient = match &job {
                    EmitJob::Snapshot { window }
                    | EmitJob::Change { window, .. }
                    | EmitJob::OpenRequest { window, .. }
                    | EmitJob::Command { window, .. }
                    | EmitJob::FocusWindow { window }
                    | EmitJob::CloseWindow { window }
                    | EmitJob::IdentityChange { window, .. }
                    | EmitJob::ExitRequest { window, .. }
                    | EmitJob::ExitStatus { window, .. } => Some(window),
                    EmitJob::Preferences { .. } => None,
                };
                // The global exit transaction reports only a child's opaque window label,
                // consent status and reason to the coordinator. Never relay a document,
                // private address, renderer receipt or ordinary scoped event across owners.
                let coordinator_status = matches!(&job, EmitJob::ExitStatus {window, event} if window == MAIN_WINDOW && event.receipt_id.is_none() && matches!(event.status.as_str(), "approved" | "cancelled" | "aborted" | "failed"));
                if !coordinator_status && recipient.is_some_and(|w| !self.owns_event_window(w)) {
                    continue;
                }
                match job {
                    EmitJob::Snapshot { window } => {
                        if let Some(change) = self.build_snapshot_event(&window) {
                            let _ = app.emit_to(
                                tauri::EventTarget::labeled(window.clone()),
                                "browser://change",
                                change,
                            );
                        }
                    }
                    EmitJob::Change { window, change } => {
                        let _ = app.emit_to(
                            tauri::EventTarget::labeled(window),
                            "browser://change",
                            change,
                        );
                    }
                    EmitJob::OpenRequest { window, event } => {
                        let _ = app.emit_to(
                            tauri::EventTarget::labeled(window),
                            "browser://open-request",
                            event,
                        );
                    }
                    EmitJob::Command { window, event } => {
                        let _ = app.emit_to(
                            tauri::EventTarget::labeled(window),
                            "browser://command",
                            event,
                        );
                    }
                    EmitJob::FocusWindow { window } => {
                        if let Some(target) = app.get_webview_window(&window) {
                            let _ = target.set_focus();
                        }
                    }
                    EmitJob::CloseWindow { window } => {
                        if let Some(target) = app.get_webview_window(&window) {
                            // Core has already run the close protocol and
                            // recorded the window as closing; destroying it
                            // avoids a second JS close-request preflight.
                            let _ = target.destroy();
                        }
                    }
                    EmitJob::Preferences { revision } => {
                        self.emit_preferences(&app, revision);
                    }
                    EmitJob::IdentityChange { window, revision } => {
                        let payload = crate::browser::identity::IdentityChangeEvent { revision };
                        let _ = app.emit_to(
                            tauri::EventTarget::labeled(window),
                            "browser://identity-change",
                            payload,
                        );
                    }
                    EmitJob::ExitRequest { window, event } => {
                        let _ = app.emit_to(
                            tauri::EventTarget::labeled(window),
                            "browser://exit-request",
                            event,
                        );
                    }
                    EmitJob::ExitStatus { window, event } => {
                        let _ = app.emit_to(
                            tauri::EventTarget::labeled(window),
                            "browser://exit-status",
                            event,
                        );
                    }
                }
            }
        }
    }

    /// Unit tests run without an `AppHandle`: capture directed emissions in
    /// the test event log instead of dropping them (and never accumulate an
    /// unbounded outbox). Production always has an app attached.
    #[cfg(test)]
    fn flush_without_app(&self) {
        let jobs = {
            let mut inner = self.lock();
            std::mem::take(&mut inner.outbox)
        };
        if jobs.is_empty() {
            return;
        }
        let mut recorded: Vec<TestEvent> = Vec::new();
        for job in jobs {
            match job {
                EmitJob::Snapshot { window } => {
                    if let Some(change) = self.build_snapshot_event(&window) {
                        recorded.push(TestEvent {
                            target: window,
                            name: "browser://change".into(),
                            payload: serde_json::to_value(change)
                                .unwrap_or(serde_json::Value::Null),
                        });
                    }
                }
                EmitJob::Change { window, change } => recorded.push(TestEvent {
                    target: window,
                    name: "browser://change".into(),
                    payload: serde_json::to_value(change).unwrap_or(serde_json::Value::Null),
                }),
                EmitJob::OpenRequest { window, event } => recorded.push(TestEvent {
                    target: window,
                    name: "browser://open-request".into(),
                    payload: serde_json::to_value(event).unwrap_or(serde_json::Value::Null),
                }),
                EmitJob::Command { window, event } => recorded.push(TestEvent {
                    target: window,
                    name: "browser://command".into(),
                    payload: serde_json::to_value(event).unwrap_or(serde_json::Value::Null),
                }),
                EmitJob::FocusWindow { window } => recorded.push(TestEvent {
                    target: window,
                    name: "browser://focus".into(),
                    payload: serde_json::Value::Null,
                }),
                EmitJob::CloseWindow { window } => recorded.push(TestEvent {
                    target: window,
                    name: "browser://close".into(),
                    payload: serde_json::Value::Null,
                }),
                EmitJob::Preferences { revision } => recorded.push(TestEvent {
                    target: "*trusted-shells*".into(),
                    name: "browser://preferences".into(),
                    payload: serde_json::json!({ "revision": revision }),
                }),
                EmitJob::IdentityChange { window, revision } => recorded.push(TestEvent {
                    target: window,
                    name: "browser://identity-change".into(),
                    payload: serde_json::json!({ "revision": revision }),
                }),
                EmitJob::ExitRequest { window, event } => recorded.push(TestEvent {
                    target: window,
                    name: "browser://exit-request".into(),
                    payload: serde_json::to_value(event).unwrap_or(serde_json::Value::Null),
                }),
                EmitJob::ExitStatus { window, event } => recorded.push(TestEvent {
                    target: window,
                    name: "browser://exit-status".into(),
                    payload: serde_json::to_value(event).unwrap_or(serde_json::Value::Null),
                }),
            }
        }
        let mut inner = self.lock();
        inner.test_events.extend(recorded);
    }

    #[cfg(not(test))]
    fn flush_without_app(&self) {
        let mut inner = self.lock();
        inner.outbox.clear();
    }

    fn emit_preferences(&self, app: &AppHandle, revision: u64) {
        let payload = PreferencesEvent { revision };
        for (label, _window) in app.webview_windows() {
            if is_trusted_shell_label(&label) && self.owns_event_window(&label) {
                let _ = app.emit_to(
                    tauri::EventTarget::labeled(label),
                    "browser://preferences",
                    payload.clone(),
                );
            }
        }
    }

    /// Queue a preference version notification to every trusted shell window.
    pub(crate) fn emit_preferences_changed(&self, revision: u64) {
        let Some(app) = self.app.get().cloned() else {
            #[cfg(test)]
            self.lock().test_events.push(TestEvent {
                target: "*trusted-shells*".into(),
                name: "browser://preferences".into(),
                payload: serde_json::json!({ "revision": revision }),
            });
            return;
        };
        self.emit_preferences(&app, revision);
    }

    /// Driver/delta callback: route a download delta to the owner window only.
    pub(crate) fn emit_download_delta(&self, delta: DownloadDelta, owner_window: &str) {
        let owner = if owner_window.trim().is_empty() {
            MAIN_WINDOW
        } else {
            owner_window
        };
        let Some(app) = self.app.get().cloned() else {
            return;
        };
        if !self.owns_event_window(owner) {
            return;
        }
        let change = {
            let inner = self.lock();
            if inner.down
                || !inner
                    .download
                    .as_ref()
                    .is_some_and(|manager| manager.delta_belongs_to(owner, &delta))
            {
                return;
            }
            let Some(lease) = inner.session.active_lease_for(owner) else {
                // An unmounted owner reads its current projection on remount.
                return;
            };
            let group_id = lease.group_id.clone();
            BrowserChange {
                epoch: inner.session.epoch,
                group_id,
                revision: inner.session.revision,
                tab_id: None,
                nav_id: None,
                kind: "download".into(),
                delta: serde_json::to_value(&delta).unwrap_or(serde_json::Value::Null),
            }
        };
        let _ = app.emit_to(
            tauri::EventTarget::labeled(owner),
            "browser://change",
            change,
        );
    }
}
