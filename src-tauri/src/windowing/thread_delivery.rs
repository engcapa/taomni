//! Window-scoped delivery for agent approval and side-effect events (issue #869).
//!
//! The Claude Code and ACP bridges used `AppHandle::emit`, which reaches every
//! webview. Every window that mounts `CcAgentBridge` (the main window and any
//! detached terminal/RDP/database window) therefore rendered its own copy of the
//! same approval card, and the `agent-cc-tool` side-effect could run twice.
//!
//! A chat turn is started by exactly one webview (`chat_stream` / `chat_send`
//! receive the calling `WebviewWindow`), so we remember `thread_id -> window
//! label` and deliver thread-scoped events to that window only. The broadcast is
//! kept as a fallback whenever the recorded owner is gone: showing an approval in
//! more than one place is bad, losing it is worse.
//!
//! Payloads delivered to a specific window carry a `windowLabel` field so the
//! receiving bridge can reject an event that was not addressed to it. The field
//! is absent on broadcast fallbacks, where every window must still be able to
//! act.

use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::Emitter;
use tauri::Manager;

/// Payload key carrying the addressed window label.
pub(crate) const WINDOW_LABEL_FIELD: &str = "windowLabel";

/// Where a thread-scoped event was delivered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Delivery {
    /// Delivered to the webview with this label.
    Target(String),
    /// Delivered to every webview because the recorded owner is gone or was
    /// never known.
    Broadcast,
}

impl Delivery {
    /// The addressed label, or `None` for a broadcast.
    pub(crate) fn label(&self) -> Option<&str> {
        match self {
            Self::Target(label) => Some(label),
            Self::Broadcast => None,
        }
    }
}

/// Registry of `thread_id -> owning window label`.
///
/// It only remembers the *last* window that started a turn for a thread. That is
/// the window whose Tao chat surface is driving the thread, so it is the one the
/// approval belongs to.
#[derive(Debug, Default)]
pub(crate) struct ThreadWindows {
    owners: Mutex<HashMap<String, String>>,
}

impl ThreadWindows {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Remember that `label` is the window currently driving `thread_id`.
    pub(crate) fn record(&self, thread_id: &str, label: &str) {
        if thread_id.is_empty() || label.is_empty() {
            return;
        }
        let mut owners = self.owners.lock().unwrap_or_else(|e| e.into_inner());
        owners.insert(thread_id.to_string(), label.to_string());
    }

    /// Window label currently driving `thread_id`, if one was recorded.
    pub(crate) fn owner(&self, thread_id: &str) -> Option<String> {
        self.owners
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(thread_id)
            .cloned()
    }

    /// Drop every thread owned by `label` (window destroyed).
    pub(crate) fn forget_label(&self, label: &str) {
        let mut owners = self.owners.lock().unwrap_or_else(|e| e.into_inner());
        owners.retain(|_, owner| owner != label);
    }

    /// Drop any owner recorded for `thread_id`.
    pub(crate) fn forget(&self, thread_id: &str) {
        self.owners
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(thread_id);
    }

    /// Drop the owner only when it is still `label`, so a delayed teardown or
    /// fallback cannot delete a newer owner recorded by another window.
    pub(crate) fn forget_owner(&self, thread_id: &str, label: &str) {
        let mut owners = self.owners.lock().unwrap_or_else(|e| e.into_inner());
        if owners.get(thread_id).is_some_and(|owner| owner == label) {
            owners.remove(thread_id);
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.owners.lock().unwrap().len()
    }
}

/// The event surface a thread-scoped event needs. Implemented for `AppHandle`;
/// unit tests substitute a recording fake so targeting and fallback are
/// observable without launching a Tauri application.
pub(crate) trait EventBus {
    /// Whether a webview with this label still exists.
    fn has_webview(&self, label: &str) -> bool;
    /// Deliver to one webview. Returns false when the delivery failed.
    fn emit_to_label(&self, label: &str, event: &str, payload: Value) -> bool;
    /// Deliver to every webview. Returns false when the delivery failed.
    fn emit_all(&self, event: &str, payload: Value) -> bool;
}

impl<R: tauri::Runtime> EventBus for tauri::AppHandle<R> {
    fn has_webview(&self, label: &str) -> bool {
        self.get_webview_window(label).is_some()
    }

    fn emit_to_label(&self, label: &str, event: &str, payload: Value) -> bool {
        self.emit_to(tauri::EventTarget::labeled(label), event, payload)
            .is_ok()
    }

    fn emit_all(&self, event: &str, payload: Value) -> bool {
        self.emit(event, payload).is_ok()
    }
}

/// Where an event for `thread_id` would be delivered right now.
pub(crate) fn plan_delivery<B: EventBus + ?Sized>(
    bus: &B,
    windows: &ThreadWindows,
    thread_id: &str,
) -> Delivery {
    match windows.owner(thread_id) {
        Some(label) if bus.has_webview(&label) => Delivery::Target(label),
        _ => Delivery::Broadcast,
    }
}

/// [`plan_delivery`] for an `AppHandle` (diagnostics and the isolated QA probe).
pub(crate) fn plan_thread_delivery(app: &tauri::AppHandle, thread_id: &str) -> Delivery {
    let state = app.state::<crate::state::AppState>();
    plan_delivery(app, &state.core.agent.thread_windows, thread_id)
}

/// Emit a thread-scoped event to the window that owns `thread_id`.
///
/// Targeted deliveries stamp [`WINDOW_LABEL_FIELD`] into the payload. When the
/// recorded window no longer exists (closed, or a renderer restart), the stale
/// mapping is dropped and the event is broadcast so the approval can still be
/// answered.
pub(crate) fn emit_thread_event<B: EventBus + ?Sized>(
    bus: &B,
    windows: &ThreadWindows,
    thread_id: &str,
    event: &str,
    payload: Value,
) -> Delivery {
    let owner = windows.owner(thread_id);
    let delivery = emit_to_window_or_broadcast(bus, owner.as_deref(), event, payload);
    if delivery == Delivery::Broadcast
        && let Some(stale) = owner
    {
        windows.forget_owner(thread_id, &stale);
    }
    delivery
}

/// Deliver to `label` when that window is alive, else broadcast.
///
/// Used both for thread-scoped events and for side effects whose target window
/// is not the thread owner (a terminal-writing tool must run in the window that
/// holds the terminal, which after a detach is a different window).
pub(crate) fn emit_to_window_or_broadcast<B: EventBus + ?Sized>(
    bus: &B,
    label: Option<&str>,
    event: &str,
    payload: Value,
) -> Delivery {
    if let Some(label) = label.filter(|label| bus.has_webview(label)) {
        let mut targeted = payload.clone();
        stamp_window_label(&mut targeted, label);
        if bus.emit_to_label(label, event, targeted) {
            return Delivery::Target(label.to_string());
        }
        // The window disappeared between the existence probe and the emit.
    }
    let _ = bus.emit_all(event, payload);
    Delivery::Broadcast
}

/// Drop routing state that named a window which no longer exists.
///
/// A closing window stays in Tauri's registry for a moment after its renderer is
/// gone. Without this cleanup the recorded owner still answers
/// `has_webview(..)`, so the next approval would be emitted into that dying
/// window instead of falling back to a broadcast — and nobody would see it.
fn forget_window_routes(app: &tauri::AppHandle, label: &str, title: &str) {
    let state = app.state::<crate::state::AppState>();
    // Narrow browser cache cleanup for any caller window (including detached
    // plugin windows whose deterministic label may be recreated later).
    for service in state.core.browser.all_services() {
        service.invalidate_open_request_caller(label);
    }
    state.core.agent.pending_approvals.window_closed(
        app,
        &state.core.agent.thread_windows,
        label,
        title,
    );
    if let Ok(mut owners) = state.core.agent.cc_tab_windows.lock() {
        owners.retain(|_, owner| owner != label);
    }
}

/// Window-lifecycle hook for every window that can own routing state.
///
/// Must be installed next to `webview_recovery::install` on the main and on
/// detached windows.
pub(crate) fn install_window_cleanup(window: &tauri::WebviewWindow) {
    let app = window.app_handle().clone();
    let label = window.label().to_owned();
    let title = window.title().unwrap_or_else(|_| label.clone());
    window.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            forget_window_routes(&app, &label, &title);
        }
    });
}

/// Emit a thread-scoped event for an `AppHandle`, resolving `AppState` itself.
pub(crate) fn emit_thread_event_for_app(
    app: &tauri::AppHandle,
    thread_id: &str,
    event: &str,
    payload: Value,
) -> Delivery {
    let state = app.state::<crate::state::AppState>();
    emit_thread_event(
        app,
        &state.core.agent.thread_windows,
        thread_id,
        event,
        payload,
    )
}

/// Event telling every window that a Claude Code approval is no longer
/// actionable. The renderer listens for exactly this name.
pub(crate) const CC_PERMISSION_RESOLVED_EVENT: &str = "agent-cc-permission-resolved";

/// Payload of [`CC_PERMISSION_RESOLVED_EVENT`].
///
/// `callId` identifies one prompt; when it is absent (thread stopped, bridge
/// exited) every pending prompt of `threadId` is resolved, which is why both
/// fields are always present.
pub(crate) fn cc_permission_resolved_payload(
    call_id: Option<&str>,
    thread_id: Option<&str>,
) -> Value {
    serde_json::json!({ "callId": call_id, "threadId": thread_id })
}

/// Broadcast that a pending Claude Code permission is no longer actionable, so
/// every window can drop a card it still shows. Resolving in one window must
/// never leave a dead card in another (issue #869).
pub(crate) fn broadcast_cc_permission_resolved(
    app: &tauri::AppHandle,
    call_id: Option<&str>,
    thread_id: Option<&str>,
) {
    app.state::<crate::state::AppState>()
        .core
        .agent
        .pending_approvals
        .dismiss_cc(thread_id, call_id);
    let _ = app.emit(
        CC_PERMISSION_RESOLVED_EVENT,
        cc_permission_resolved_payload(call_id, thread_id),
    );
}

fn stamp_window_label(payload: &mut Value, label: &str) {
    if let Some(object) = payload.as_object_mut() {
        object.insert(
            WINDOW_LABEL_FIELD.to_string(),
            Value::String(label.to_string()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Default)]
    struct FakeBus {
        live: RefCell<Vec<String>>,
        targeted: RefCell<Vec<(String, String, Value)>>,
        broadcasts: RefCell<Vec<(String, Value)>>,
        fail_targeted: AtomicBool,
    }

    impl FakeBus {
        fn with_windows(labels: &[&str]) -> Self {
            let bus = FakeBus::default();
            *bus.live.borrow_mut() = labels.iter().map(|l| l.to_string()).collect();
            bus
        }
    }

    impl EventBus for FakeBus {
        fn has_webview(&self, label: &str) -> bool {
            self.live.borrow().iter().any(|l| l == label)
        }

        fn emit_to_label(&self, label: &str, event: &str, payload: Value) -> bool {
            if self.fail_targeted.load(Ordering::SeqCst) {
                return false;
            }
            self.targeted
                .borrow_mut()
                .push((label.to_string(), event.to_string(), payload));
            true
        }

        fn emit_all(&self, event: &str, payload: Value) -> bool {
            self.broadcasts
                .borrow_mut()
                .push((event.to_string(), payload));
            true
        }
    }

    #[test]
    fn browser_off_notice_has_no_request_body_or_fallback_to_another_window() {
        use crate::agent::browser_off::notify_owner;
        let bus = FakeBus::with_windows(&["main", "terminal-A"]);
        let windows = ThreadWindows::new();
        notify_owner(&bus, &windows, "unknown");
        windows.record("private-thread", "terminal-A");
        notify_owner(&bus, &windows, "private-thread");
        bus.fail_targeted.store(true, Ordering::SeqCst);
        notify_owner(&bus, &windows, "private-thread");
        bus.fail_targeted.store(false, Ordering::SeqCst);
        windows.forget_label("terminal-A");
        notify_owner(&bus, &windows, "private-thread");
        windows.record("private-thread", "gone");
        notify_owner(&bus, &windows, "private-thread");
        assert!(bus.broadcasts.borrow().is_empty());
        let target = bus.targeted.borrow();
        assert_eq!(target.len(), 1);
        assert_eq!(target[0].0, "terminal-A");
        assert_eq!(target[0].1, "agent-browser-unavailable");
        assert_eq!(target[0].2, json!({"windowLabel": "terminal-A"}));
    }

    #[test]
    fn browser_off_approval_cannot_be_displayed_resolved_or_replayed_on_reattach() {
        use crate::windowing::pending_approvals::{ApprovalId, PendingApprovals};
        let approvals = PendingApprovals::default();
        let bus = FakeBus::with_windows(&["main", "terminal-A"]);
        let windows = ThreadWindows::new();
        windows.record("thread-1", "terminal-A");
        approvals.publish(
            &bus,
            &windows,
            ApprovalId::Cc("old-approval".into()),
            "thread-1",
            json!({ "threadId": "thread-1", "callId": "old-approval", "tool": "browser.read",
                "args": {"url":"private-page", "legacyPermission":"allow-session"} }),
        );
        assert!(
            approvals
                .replay("terminal-A", "agent-cc-permission")
                .is_empty()
        );
        approvals.window_closed(&bus, &windows, "terminal-A", "Build session");
        assert!(approvals.replay("main", "agent-cc-permission").is_empty());
        assert!(approvals.take_cc("old-approval", "main").is_err());
        assert!(bus.targeted.borrow().is_empty() && bus.broadcasts.borrow().is_empty());
    }

    #[test]
    fn pending_cc_moves_once_to_main_with_its_original_identity_and_source() {
        use crate::windowing::pending_approvals::{ApprovalId, PendingApprovals};
        let approvals = PendingApprovals::default();
        let bus = FakeBus::with_windows(&["main", "terminal-A", "terminal-B"]);
        let windows = ThreadWindows::new();
        windows.record("thread-1", "terminal-A");
        approvals.publish(
            &bus,
            &windows,
            ApprovalId::Cc("call-1".into()),
            "thread-1",
            prompt_payload(),
        );
        approvals.window_closed(&bus, &windows, "terminal-A", "Build session");
        approvals.window_closed(&bus, &windows, "terminal-A", "Build session");
        let target = bus.targeted.borrow();
        assert_eq!(target.len(), 2);
        assert_eq!(target[0].0, "terminal-A");
        assert_eq!(target[1].0, "main");
        assert_eq!(target[1].2["sourceWindowTitle"], "Build session");
        assert_eq!(target[1].2["callId"], target[0].2["callId"]);
        assert_eq!(
            approvals.replay("main", "agent-cc-permission"),
            vec![target[1].2.clone()]
        );
        assert!(
            approvals
                .replay("terminal-A", "agent-cc-permission")
                .is_empty()
        );
        assert!(approvals.take_cc("call-1", "terminal-A").is_err());
        assert!(approvals.take_cc("call-1", "main").is_ok());
        assert!(approvals.take_cc("call-1", "main").is_err());
        assert!(approvals.replay("main", "agent-cc-permission").is_empty());
        assert!(bus.broadcasts.borrow().is_empty());
    }

    #[test]
    fn pending_acp_handoff_preserves_provider_options_and_skips_ended_calls() {
        use crate::windowing::pending_approvals::{ApprovalId, PendingApprovals};
        let approvals = PendingApprovals::default();
        let bus = FakeBus::with_windows(&["main", "terminal-A", "terminal-B"]);
        let windows = ThreadWindows::new();
        windows.record("thread-1", "terminal-A");
        for owner in ["media", "chat"] {
            approvals.publish(&bus, &windows, ApprovalId::Acp {
                thread: "thread-1".into(), owner: owner.into(), call: "call-1".into(),
            }, "thread-1", json!({ "threadId":"thread-1", "callId":"call-1", "permissionOwnerId":owner, "options":[{"optionId":"once", "kind":"allow_once"}]}));
        }
        assert!(
            approvals
                .take_acp("thread-1", None, "call-1", "terminal-A", Some("once"))
                .is_err()
        );
        approvals.dismiss_acp("thread-1", Some("chat"), Some("call-1"));
        approvals.window_closed(&bus, &windows, "terminal-A", "Build session");
        let restored = approvals.replay("main", "agent-acp-permission");
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0]["permissionOwnerId"], "media");
        assert_eq!(restored[0]["options"][0]["optionId"], "once");
        assert!(
            approvals
                .take_acp("thread-1", Some("media"), "call-1", "terminal-A", None)
                .is_err()
        );
        assert!(
            approvals
                .take_acp("thread-1", Some("media"), "call-1", "main", Some("unknown"))
                .is_err()
        );
        assert_eq!(
            approvals
                .take_acp("thread-1", Some("media"), "call-1", "main", Some("once"))
                .unwrap(),
            "media"
        );
        assert!(approvals.replay("main", "agent-acp-permission").is_empty());
        assert!(bus.broadcasts.borrow().is_empty());
    }

    fn prompt_payload() -> Value {
        json!({ "callId": "call-1", "threadId": "thread-1", "tool": "Bash" })
    }

    #[test]
    fn records_and_replaces_the_owning_window() {
        let windows = ThreadWindows::new();
        assert_eq!(windows.owner("thread-1"), None);
        windows.record("thread-1", "main");
        assert_eq!(windows.owner("thread-1").as_deref(), Some("main"));
        windows.record("thread-1", "terminal-abc");
        assert_eq!(windows.owner("thread-1").as_deref(), Some("terminal-abc"));
        assert_eq!(windows.len(), 1);
    }

    #[test]
    fn ignores_empty_identifiers() {
        let windows = ThreadWindows::new();
        windows.record("", "main");
        windows.record("thread-1", "");
        assert_eq!(windows.owner("thread-1"), None);
        assert_eq!(windows.owner(""), None);
        assert_eq!(windows.len(), 0);
    }

    #[test]
    fn targeted_event_carries_its_window_label() {
        let windows = ThreadWindows::new();
        windows.record("thread-1", "terminal-abc");
        let bus = FakeBus::with_windows(&["main", "terminal-abc"]);

        let delivery = emit_thread_event(
            &bus,
            &windows,
            "thread-1",
            "agent-cc-permission",
            prompt_payload(),
        );

        assert_eq!(delivery, Delivery::Target("terminal-abc".into()));
        assert!(bus.broadcasts.borrow().is_empty());
        let targeted = bus.targeted.borrow();
        assert_eq!(targeted.len(), 1);
        assert_eq!(targeted[0].0, "terminal-abc");
        assert_eq!(targeted[0].1, "agent-cc-permission");
        assert_eq!(targeted[0].2["windowLabel"], "terminal-abc");
        // The original prompt data is preserved.
        assert_eq!(targeted[0].2["callId"], "call-1");
        assert_eq!(targeted[0].2["tool"], "Bash");
    }

    #[test]
    fn only_the_owning_window_receives_the_event() {
        let windows = ThreadWindows::new();
        windows.record("thread-1", "main");
        let bus = FakeBus::with_windows(&["main", "terminal-abc"]);

        emit_thread_event(
            &bus,
            &windows,
            "thread-1",
            "agent-cc-tool",
            json!({ "callId": "call-1" }),
        );

        let targeted = bus.targeted.borrow();
        assert_eq!(targeted.len(), 1, "exactly one window must be addressed");
        assert_eq!(targeted[0].0, "main");
    }

    #[test]
    fn explicit_window_delivery_targets_only_that_window() {
        let bus = FakeBus::with_windows(&["main", "terminal-abc"]);

        let delivery = emit_to_window_or_broadcast(
            &bus,
            Some("terminal-abc"),
            "agent-cc-tool",
            json!({ "callId": "call-1" }),
        );

        assert_eq!(delivery, Delivery::Target("terminal-abc".into()));
        assert_eq!(bus.targeted.borrow()[0].0, "terminal-abc");
        assert_eq!(bus.targeted.borrow()[0].2["windowLabel"], "terminal-abc");
        assert!(bus.broadcasts.borrow().is_empty());
    }

    #[test]
    fn explicit_window_delivery_broadcasts_for_a_dead_or_unknown_window() {
        let bus = FakeBus::with_windows(&["main"]);

        for label in [None, Some("terminal-closed")] {
            let delivery = emit_to_window_or_broadcast(
                &bus,
                label,
                "agent-cc-tool",
                json!({ "callId": "call-1" }),
            );
            assert_eq!(delivery, Delivery::Broadcast);
        }

        let broadcasts = bus.broadcasts.borrow();
        assert_eq!(broadcasts.len(), 2);
        assert!(
            broadcasts
                .iter()
                .all(|(_, payload)| payload.get(WINDOW_LABEL_FIELD).is_none()),
            "broadcasts must not be addressed to one window"
        );
    }

    #[test]
    fn missing_window_falls_back_to_broadcast_without_a_window_label() {
        let windows = ThreadWindows::new();
        windows.record("thread-1", "terminal-closed");
        let bus = FakeBus::with_windows(&["main"]);

        let delivery = emit_thread_event(
            &bus,
            &windows,
            "thread-1",
            "agent-cc-permission",
            prompt_payload(),
        );

        assert_eq!(delivery, Delivery::Broadcast);
        assert!(bus.targeted.borrow().is_empty());
        let broadcasts = bus.broadcasts.borrow();
        assert_eq!(broadcasts.len(), 1);
        assert_eq!(broadcasts[0].0, "agent-cc-permission");
        assert!(
            broadcasts[0].1.get(WINDOW_LABEL_FIELD).is_none(),
            "a broadcast must stay addressed to every window"
        );
        assert_eq!(
            windows.owner("thread-1"),
            None,
            "the stale owner mapping is dropped"
        );
    }

    #[test]
    fn unknown_thread_broadcasts() {
        let windows = ThreadWindows::new();
        let bus = FakeBus::with_windows(&["main", "terminal-abc"]);

        let delivery = emit_thread_event(
            &bus,
            &windows,
            "thread-without-turn",
            "agent-acp-permission",
            json!({ "callId": "acp-1" }),
        );

        assert_eq!(delivery, Delivery::Broadcast);
        assert_eq!(bus.broadcasts.borrow().len(), 1);
        assert!(bus.targeted.borrow().is_empty());
    }

    #[test]
    fn failed_targeted_emit_does_not_lose_the_event() {
        let windows = ThreadWindows::new();
        windows.record("thread-1", "terminal-closing");
        let bus = FakeBus::with_windows(&["terminal-closing"]);
        bus.fail_targeted.store(true, Ordering::SeqCst);

        let delivery = emit_thread_event(
            &bus,
            &windows,
            "thread-1",
            "agent-cc-permission",
            prompt_payload(),
        );

        assert_eq!(delivery, Delivery::Broadcast);
        let broadcasts = bus.broadcasts.borrow();
        assert_eq!(broadcasts.len(), 1);
        assert!(broadcasts[0].1.get(WINDOW_LABEL_FIELD).is_none());
    }

    #[test]
    fn forget_label_drops_every_thread_owned_by_a_destroyed_window() {
        let windows = ThreadWindows::new();
        windows.record("thread-a", "terminal-gone");
        windows.record("thread-b", "main");
        windows.record("thread-c", "terminal-gone");

        windows.forget_label("terminal-gone");

        assert_eq!(windows.owner("thread-a"), None);
        assert_eq!(windows.owner("thread-c"), None);
        assert_eq!(windows.owner("thread-b").as_deref(), Some("main"));
    }

    #[test]
    fn forget_owner_does_not_drop_a_newer_owner() {
        let windows = ThreadWindows::new();
        windows.record("thread-1", "terminal-new");
        windows.forget_owner("thread-1", "terminal-old");
        assert_eq!(windows.owner("thread-1").as_deref(), Some("terminal-new"));
        windows.forget_owner("thread-1", "terminal-new");
        assert_eq!(windows.owner("thread-1"), None);
    }

    #[test]
    fn resolution_payload_identifies_one_call_or_a_whole_thread() {
        let one = cc_permission_resolved_payload(Some("call-1"), Some("thread-1"));
        assert_eq!(one["callId"], "call-1");
        assert_eq!(one["threadId"], "thread-1");

        // A stopped thread has no single call id; every prompt of the thread is
        // resolved, so the field stays explicit rather than disappearing.
        let thread_wide = cc_permission_resolved_payload(None, Some("thread-1"));
        assert!(thread_wide["callId"].is_null());
        assert_eq!(thread_wide["threadId"], "thread-1");
        assert_eq!(thread_wide.as_object().map(|o| o.len()), Some(2));
    }

    #[test]
    fn resolved_event_name_matches_the_renderer_listener() {
        // Pinned because the Rust emitter and the TSX listener are edited
        // independently; a rename on either side would silently stop cards from
        // clearing, which is exactly the bug this event fixes.
        assert_eq!(CC_PERMISSION_RESOLVED_EVENT, "agent-cc-permission-resolved");
    }

    #[test]
    fn non_object_payload_is_still_delivered() {
        // Defensive: the bridges always send objects, but a future event must
        // not crash the delivery path or silently drop the payload.
        let windows = ThreadWindows::new();
        windows.record("thread-1", "main");
        let bus = FakeBus::with_windows(&["main"]);

        let delivery = emit_thread_event(&bus, &windows, "thread-1", "evt", json!("plain"));

        assert_eq!(delivery, Delivery::Target("main".into()));
        assert_eq!(bus.targeted.borrow()[0].2, json!("plain"));
    }
}
