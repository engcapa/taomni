//! Native driver event processing (contract §1/§10.1).
//!
//! Called on the browser event worker thread (or directly in unit tests).
//! Driver events update authoritative tab state, history, checkpoints and
//! targeted events. `find` and `notice` carry the current session revision
//! without bumping it; all other state changes bump it once.

mod address_scope;
use super::driver::DriverEvent;
use super::model::*;
use super::policy::validate_web_url;
use super::service::BrowserService;
use super::service::Inner;
use super::session::*;
use super::session_tabs::{load_tab_view, sync_visible_tab};
use super::store::now_ms;
use std::sync::Arc;

pub(crate) fn safe_notice_url(url: &str) -> Option<String> {
    validate_web_url(url).ok().map(|parsed| parsed.to_string())
}

fn new_window_blocked_code(reason: &str) -> &'static str {
    match reason {
        "unknown-method" => "new-window-unknown",
        "post" | "non-get" => "new-window-post",
        "opener" => "new-window-opener",
        _ => "popup-blocked",
    }
}

fn sanitize_detail(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || *ch == '-')
        .take(40)
        .collect();
    if cleaned.is_empty() {
        fallback.into()
    } else {
        cleaned
    }
}

impl BrowserService {
    pub(crate) fn on_driver_event(self: &Arc<Self>, event: DriverEvent) {
        self.on_driver_event_from(None, event);
    }

    /// Process one native callback with its Core-issued view epoch (if any).
    /// A callback from a retired/quarantined view generation is discarded
    /// before it can alter the successor view's UI, history or failure state.
    pub(crate) fn on_driver_event_from(
        self: &Arc<Self>,
        view_epoch: Option<u64>,
        event: DriverEvent,
    ) {
        if std::env::var_os("TAOMNI_QA_DEBUG_BROWSER").is_some() {
            eprintln!(
                "[browser-debug] driver event (epoch={view_epoch:?}): {:?}",
                std::mem::discriminant(&event)
            );
        }
        let mut inner = self.lock();
        let event = match event {
            DriverEvent::NativeDownload { binding, event } => {
                self.handle_bound_download_event(&mut inner, binding.as_ref(), *event);
                drop(inner);
                self.flush();
                return;
            }
            event => event,
        };
        if inner.down || inner.exiting {
            self.abort_unaccepted_engine_download(&mut inner, &event);
            return;
        }
        // DocumentRejected still performs token-conditioned cleanup for a
        // stale epoch; other callbacks from a retired generation are dropped.
        let document_rejected = matches!(&event, DriverEvent::DocumentRejected { .. });
        if !document_rejected {
            let stale = match (&event, view_epoch) {
                (_, Some(epoch)) => !event.tab_id().is_some_and(|tab_id| {
                    inner
                        .session
                        .tab(tab_id)
                        .is_some_and(|tab| tab.view_epoch == epoch)
                }),
                (
                    DriverEvent::DownloadRequested {
                        tab_id,
                        transport: DownloadTransport::EngineManaged,
                        engine_transfer_id: Some(_),
                        ..
                    },
                    None,
                ) => inner.session.tab(tab_id).is_none(),
                _ => false,
            };
            if stale {
                self.abort_unaccepted_engine_download(&mut inner, &event);
                return;
            }
        }
        if matches!(
            &event,
            DriverEvent::DownloadRequested { .. } | DriverEvent::DownloadRejected { .. }
        ) {
            // Production native intake must bring immutable binding evidence.
            #[cfg(test)]
            self.handle_download_event(&mut inner, event);
            #[cfg(not(test))]
            self.abort_unaccepted_engine_download(&mut inner, &event);
            drop(inner);
            self.flush();
            return;
        }
        match event {
            #[cfg(windows)]
            DriverEvent::Popup {
                tab_id,
                request,
                origin,
                gesture,
                protocol,
            } => {
                self.popup_requested(&mut inner, &tab_id, request, origin, gesture, protocol);
            }
            #[cfg(windows)]
            DriverEvent::PopupClosed { tab_id, opener } => {
                if let Some(ctx) = super::popup::context(&inner, &tab_id) {
                    let active = inner
                        .session
                        .group(&ctx.group_id)
                        .is_some_and(|g| g.active_tab_id.as_ref() == Some(&tab_id));
                    if self.act_close(&mut inner, None, &ctx, &tab_id).is_ok()
                        && active
                        && inner.session.tab(&opener).is_some_and(|tab| tab.view_ready)
                    {
                        let _ = self.act_select(&mut inner, None, &ctx, &opener);
                    }
                }
            }
            DriverEvent::LoadStarted {
                tab_id,
                url,
                is_main_frame,
                method,
                user_gesture: _,
                is_redirect,
            } => {
                if !is_main_frame {
                    return;
                }
                let Ok(parsed) = validate_web_url(&url) else {
                    return;
                };
                let canonical = parsed.to_string();
                let explicit_unknown = method.as_deref() == Some("UNKNOWN");
                let method_known = method.as_deref().is_some_and(|value| value != "UNKNOWN");
                let method = normalize_method(method);
                let Some((group_index, tab_index)) = inner.session.locate_tab(&tab_id) else {
                    return;
                };
                {
                    let tab = &mut inner.session.groups[group_index].tabs[tab_index];
                    if tab.kind != TabKind::Web {
                        return;
                    }
                    let same_pending = tab.pending_url.as_deref() == Some(canonical.as_str());
                    if is_redirect {
                        // Redirects of the in-flight navigation replace its
                        // target; do not resurrect a failed/crashed/stopped tab.
                        if matches!(
                            tab.phase,
                            TabPhase::Failed | TabPhase::Crashed | TabPhase::Stopped
                        ) {
                            return;
                        }
                        tab.pending_url = Some(canonical.clone());
                        // Redirects never upgrade an unknown method or turn a
                        // known POST into a replayable GET. An explicit
                        // conflict/unknown evidence clears a prior known value.
                        if explicit_unknown {
                            tab.nav_method = None;
                            tab.nav_method_known = false;
                        }
                        tab.phase = TabPhase::Loading;
                    } else if same_pending {
                        // Same navigation requested by Core. A failed/stopped
                        // tab can be restarted internally by WebKit (error page
                        // or retry); keep the error until a Core action reloads.
                        if matches!(
                            tab.phase,
                            TabPhase::Failed | TabPhase::Crashed | TabPhase::Stopped
                        ) {
                            return;
                        }
                        if explicit_unknown {
                            tab.nav_method = None;
                            tab.nav_method_known = false;
                        } else if method_known {
                            tab.nav_method = method;
                            tab.nav_method_known = true;
                        }
                        tab.phase = TabPhase::Loading;
                        tab.error = None;
                    } else if tab.phase == TabPhase::Failed || tab.phase == TabPhase::Crashed {
                        // Late/internal load after a failure: wait for Retry.
                        return;
                    } else if tab.phase == TabPhase::Stopped
                        && tab.committed_url.as_deref() == Some(canonical.as_str())
                    {
                        // Ignore WebKit restarting the stopped URL.
                        return;
                    } else if tab.phase == TabPhase::Loading && tab.pending_url.is_some() {
                        // A Core navigation is pending with another target; a
                        // different non-redirect load is stale/internal.
                        return;
                    } else {
                        // Page-initiated navigation (link click, form, history).
                        tab.begin_navigation_known(method, method_known);
                        tab.pending_url = Some(canonical.clone());
                    }
                }
                let window = inner.session.groups[group_index].window_label.clone();
                inner.session.bump();
                let revision = inner.session.revision;
                let nav_id = inner.session.tab(&tab_id).map(|tab| tab.nav_id);
                let _ = revision;
                self.push_tab_event(&mut inner, &tab_id, &window);
                self.persist_checkpoint(&mut inner, &window);
                let _ = nav_id;
            }
            event @ (DriverEvent::LoadCommitted { .. }
            | DriverEvent::LoadCommittedWithMethod { .. }) => {
                let (tab_id, url, observed_method) = match event {
                    DriverEvent::LoadCommitted { tab_id, url } => (tab_id, url, None),
                    DriverEvent::LoadCommittedWithMethod {
                        tab_id,
                        url,
                        method,
                    } => (tab_id, url, Some(method)),
                    _ => unreachable!(),
                };
                let Ok(parsed) = validate_web_url(&url) else {
                    // Only a native token-bearing rejection can destroy a view;
                    // URL events are independently revalidated, never trusted.
                    return;
                };
                let canonical = parsed.to_string();
                let Some((group_index, tab_index)) = inner.session.locate_tab(&tab_id) else {
                    return;
                };
                {
                    let tab = &mut inner.session.groups[group_index].tabs[tab_index];
                    if tab.kind != TabKind::Web || tab.phase != TabPhase::Loading {
                        return;
                    }
                    if let Some(observed) = observed_method {
                        tab.nav_method_known = observed.is_some();
                        tab.nav_method = observed;
                    }
                    tab.committed_url = Some(canonical.clone());
                    tab.committed_method = tab.nav_method.clone();
                    tab.committed_method_known = tab.nav_method_known;
                    tab.nav_committed = true;
                    tab.pending_url = Some(canonical.clone());
                    tab.error = None;
                }
                let window = inner.session.groups[group_index].window_label.clone();
                inner.session.bump();
                self.push_tab_event(&mut inner, &tab_id, &window);
                self.persist_checkpoint(&mut inner, &window);
            }
            DriverEvent::LoadFinished { tab_id, url } => {
                let Ok(parsed) = validate_web_url(&url) else {
                    // Only a native token-bearing rejection can destroy a view;
                    // URL events are independently revalidated, never trusted.
                    return;
                };
                let canonical = parsed.to_string();
                let Some((group_index, tab_index)) = inner.session.locate_tab(&tab_id) else {
                    return;
                };
                let group_id = inner.session.groups[group_index].id.clone();
                {
                    let tab = &inner.session.groups[group_index].tabs[tab_index];
                    if tab.kind != TabKind::Web || tab.phase != TabPhase::Loading {
                        return;
                    }
                    // A finished load for a superseded navigation must not mark
                    // the new pending target as committed/ready.
                    if let Some(pending) = tab.pending_url.as_deref() {
                        if pending != canonical.as_str() {
                            return;
                        }
                    }
                }
                let (window, title, should_record) = {
                    let tab = &mut inner.session.groups[group_index].tabs[tab_index];
                    tab.committed_url = Some(canonical.clone());
                    tab.committed_method = tab.nav_method.clone();
                    tab.committed_method_known = tab.nav_method_known;
                    tab.pending_url = None;
                    tab.phase = TabPhase::Ready;
                    tab.error = None;
                    tab.nav_committed = true;
                    if self.paths.remote_browser() && let Some(app)=self.app_handle() {
                        use tauri::Manager;
                        app.state::<crate::AppState>().legacy.mobile.desktop.mark_browser_loaded();
                    }
                    let fallback = super::model::title_fallback(Some(&canonical));
                    if tab.title.trim().is_empty() && !fallback.is_empty() {
                        tab.title = fallback;
                    }
                    let title = tab.effective_title(Some(&canonical));
                    let should_record = !tab.nav_history_recorded
                        && tab.is_navigation_get()
                        && tab.last_history_url.as_deref() != Some(canonical.as_str());
                    if should_record {
                        tab.nav_history_recorded = true;
                        tab.last_history_url = Some(canonical.clone());
                    }
                    (
                        inner.session.groups[group_index].window_label.clone(),
                        title,
                        should_record,
                    )
                };
                if should_record && !inner.vault_locked {
                    if let Some(history_id) =
                        self.record_visit(&mut inner, &window, &canonical, &title)
                    {
                        if let Some(tab) = inner.session.tab_mut(&tab_id) {
                            tab.last_history_id = Some(history_id);
                        }
                    }
                }
                inner.session.bump();
                sync_visible_tab(&inner, &window, &group_id, Some(&tab_id));
                self.push_tab_event(&mut inner, &tab_id, &window);
                self.persist_checkpoint(&mut inner, &window);
            }
            DriverEvent::LoadFailed {
                tab_id,
                url,
                is_main_frame,
                error,
            } => {
                if !is_main_frame {
                    return;
                }
                let failed_url = validate_web_url(&url).ok().map(|parsed| parsed.to_string());
                let Some((group_index, tab_index)) = inner.session.locate_tab(&tab_id) else {
                    return;
                };
                let group_id = inner.session.groups[group_index].id.clone();
                let window = inner.session.groups[group_index].window_label.clone();
                {
                    let tab = &inner.session.groups[group_index].tabs[tab_index];
                    if tab.kind != TabKind::Web || tab.phase != TabPhase::Loading {
                        return;
                    }
                }
                {
                    let tab = &mut inner.session.groups[group_index].tabs[tab_index];
                    match error.code {
                        ErrorCode::Cancelled => {
                            tab.phase = TabPhase::Stopped;
                            tab.error = None;
                            tab.pending_url = None;
                        }
                        ErrorCode::EngineCrashed => {
                            tab.phase = TabPhase::Crashed;
                            tab.error = Some(error);
                            tab.pending_url = None;
                            tab.view_ready = false;
                            tab.retire_view_epoch();
                        }
                        _ => {
                            tab.phase = TabPhase::Failed;
                            tab.error = Some(error);
                            // Keep the failed target as pendingUrl so the
                            // address bar shows it and Retry re-requests it
                            // instead of reloading the previous committed page.
                            tab.pending_url = failed_url;
                        }
                    }
                }
                inner.session.bump();
                sync_visible_tab(&inner, &window, &group_id, Some(&tab_id));
                self.push_tab_event(&mut inner, &tab_id, &window);
                self.persist_checkpoint(&mut inner, &window);
            }
            DriverEvent::DocumentRejected { tab_id, token } => {
                let mutate_state = match view_epoch {
                    None => true,
                    Some(epoch) => inner
                        .session
                        .tab(&tab_id)
                        .is_some_and(|tab| tab.view_epoch == epoch),
                };
                self.reject_document(&mut inner, &tab_id, token, mutate_state);
            }
            DriverEvent::TitleChanged { tab_id, title } => {
                let Some((group_index, tab_index)) = inner.session.locate_tab(&tab_id) else {
                    return;
                };
                let window = inner.session.groups[group_index].window_label.clone();
                let cleaned = sanitize_title(&title);
                let ready_history_id = {
                    let tab = &mut inner.session.groups[group_index].tabs[tab_index];
                    if matches!(tab.phase, TabPhase::Failed | TabPhase::Crashed) {
                        return;
                    }
                    tab.title = cleaned.clone();
                    if tab.phase == TabPhase::Ready {
                        tab.last_history_id.clone()
                    } else {
                        None
                    }
                };
                if !cleaned.is_empty() {
                    if let Some(history_id) = ready_history_id {
                        if let Some(history) = inner.history.as_mut() {
                            let _ = history.update_title(&history_id, &cleaned);
                        }
                    }
                }
                inner.session.bump();
                self.push_tab_event(&mut inner, &tab_id, &window);
                self.persist_checkpoint(&mut inner, &window);
            }
            DriverEvent::UriChanged {
                tab_id,
                url,
                is_main_frame,
            } => {
                if !is_main_frame {
                    return;
                }
                let Ok(parsed) = validate_web_url(&url) else {
                    return;
                };
                let canonical = parsed.to_string();
                let Some((group_index, tab_index)) = inner.session.locate_tab(&tab_id) else {
                    return;
                };
                let window = inner.session.groups[group_index].window_label.clone();
                let (record, title) = {
                    let tab = &mut inner.session.groups[group_index].tabs[tab_index];
                    if tab.kind != TabKind::Web {
                        return;
                    }
                    if matches!(
                        tab.phase,
                        TabPhase::Failed | TabPhase::Crashed | TabPhase::Stopped
                    ) {
                        return;
                    }
                    if tab.phase == TabPhase::Loading && !tab.nav_committed {
                        // WebKit may roll the URI back to the previous committed
                        // page when a provisional load fails; keep the pending
                        // target so the failure and Retry still refer to it.
                        if tab.committed_url.as_deref() != Some(canonical.as_str()) {
                            tab.pending_url = Some(canonical.clone());
                        }
                        (false, String::new())
                    } else {
                        let same = tab.committed_url.as_deref() == Some(canonical.as_str());
                        tab.committed_url = Some(canonical.clone());
                        tab.committed_method = tab.nav_method.clone();
                        tab.committed_method_known = tab.nav_method_known;
                        if tab.phase == TabPhase::Ready {
                            tab.pending_url = None;
                        } else {
                            tab.pending_url = Some(canonical.clone());
                        }
                        let fallback = super::model::title_fallback(Some(&canonical));
                        if tab.title.trim().is_empty() && !fallback.is_empty() {
                            tab.title = fallback;
                        }
                        let title = tab.effective_title(Some(&canonical));
                        let record =
                            !same && tab.last_history_url.as_deref() != Some(canonical.as_str());
                        if record {
                            tab.last_history_url = Some(canonical.clone());
                        }
                        (record, title)
                    }
                };
                if record && !inner.vault_locked {
                    if let Some(history_id) =
                        self.record_visit(&mut inner, &window, &canonical, &title)
                    {
                        if let Some(tab) = inner.session.tab_mut(&tab_id) {
                            tab.last_history_id = Some(history_id);
                        }
                    }
                }
                inner.session.bump();
                self.push_tab_event(&mut inner, &tab_id, &window);
                self.persist_checkpoint(&mut inner, &window);
            }
            DriverEvent::HistoryChanged {
                tab_id,
                can_go_back,
                can_go_forward,
            } => {
                let Some((group_index, tab_index)) = inner.session.locate_tab(&tab_id) else {
                    return;
                };
                let window = inner.session.groups[group_index].window_label.clone();
                {
                    let tab = &mut inner.session.groups[group_index].tabs[tab_index];
                    if !tab.view_ready
                        && tab.phase == TabPhase::Failed
                        && tab.error.as_ref().is_some_and(|error| {
                            error.detail_id.as_deref() == Some("navigation-blocked")
                        })
                    {
                        return;
                    }
                    tab.can_go_back = can_go_back;
                    tab.can_go_forward = can_go_forward;
                }
                inner.session.bump();
                self.push_tab_event(&mut inner, &tab_id, &window);
            }
            DriverEvent::NewWindowRequest {
                tab_id,
                url,
                method,
                user_gesture,
                opener,
            } => {
                // A late event cannot borrow another group's active tab.
                let Some(owner) = inner.session.tab_window(&tab_id) else {
                    return;
                };
                let Some(group_id) = inner.session.tab_group_id(&tab_id) else {
                    return;
                };
                if !user_gesture || opener {
                    self.push_notice(
                        &mut inner,
                        &owner,
                        Some(&tab_id),
                        "popup-blocked",
                        Some("popup"),
                        None,
                        None,
                    );
                    drop(inner);
                    self.flush();
                    return;
                }
                if self.reject_local_new_window(&mut inner,&tab_id,&owner,&url) {
                    drop(inner); self.flush(); return;
                }
                let safe_url = safe_notice_url(&url);
                if !method.eq_ignore_ascii_case("GET") {
                    self.push_notice(
                        &mut inner,
                        &owner,
                        Some(&tab_id),
                        "new-window-post",
                        Some("new-window-non-get"),
                        safe_url.as_ref().map(|_| "openExternal"),
                        safe_url.as_deref(),
                    );
                    drop(inner);
                    self.flush();
                    return;
                }
                let Ok(parsed) = validate_web_url(&url) else {
                    self.push_notice(
                        &mut inner,
                        &owner,
                        Some(&tab_id),
                        "POLICY_DENIED",
                        Some("new-window-url"),
                        None,
                        None,
                    );
                    drop(inner);
                    self.flush();
                    return;
                };
                let canonical = parsed.to_string();
                let window = owner;
                let mut tab = TabState::web(
                    Some(canonical.clone()),
                    String::new(),
                    TabPhase::Loading,
                    false,
                    1.0,
                );
                tab.id = new_id("tab");
                tab.begin_navigation(Some("GET".to_string()));
                tab.pending_url = Some(canonical.clone());
                let new_tab_id = tab.id.clone();
                if let Some(group) = inner.session.group_mut(&group_id) {
                    group.active_tab_id = Some(new_tab_id.clone());
                    group.tabs.push(tab);
                }
                inner
                    .session
                    .touch_active(&group_id, Some(new_tab_id.clone()));
                inner.session.bump();
                let app = self.app_handle();
                // load_tab_view keeps the pending URL and a retryable failed tab on error.
                let loaded = load_tab_view(&mut inner, app.as_ref(), &new_tab_id);
                debug_assert!(
                    loaded
                        || inner
                            .session
                            .tab(&new_tab_id)
                            .is_some_and(|tab| tab.error.is_some())
                );
                sync_visible_tab(&inner, &window, &group_id, Some(&new_tab_id));
                self.push_snapshot(&mut inner, &window);
                self.persist_checkpoint(&mut inner, &window);
            }
            DriverEvent::ExternalProtocol { tab_id, scheme: _ } => {
                let owner = inner
                    .session
                    .tab_window(&tab_id)
                    .unwrap_or_else(|| MAIN_WINDOW.to_string());
                self.push_notice(
                    &mut inner,
                    &owner,
                    Some(&tab_id),
                    "external-protocol",
                    Some("external-protocol"),
                    Some("openExternal"),
                    None,
                );
            }
            DriverEvent::SitePermission {tab_id,window,request,origin,kind}=>{self.site_requested(&mut inner,&request,&window,&tab_id,&origin,&kind,view_epoch);}
            DriverEvent::PermissionDenied { tab_id, kind } => {
                let owner = inner
                    .session
                    .tab_window(&tab_id)
                    .unwrap_or_else(|| MAIN_WINDOW.to_string());
                let (code, detail) = if kind=="local-address-scope" { ("local-address-scope",kind.clone()) } else if kind == "file-chooser" {
                    ("file-picker-denied", "file-chooser".to_string())
                } else {
                    (
                        "permission-denied",
                        format!("permission-{}", sanitize_detail(&kind, "denied")),
                    )
                };
                self.push_notice(
                    &mut inner,
                    &owner,
                    Some(&tab_id),
                    code,
                    Some(&detail),
                    None,
                    None,
                );
            }
            DriverEvent::NewWindowBlocked {
                tab_id,
                url,
                reason,
            } => {
                let Some(owner) = inner.session.tab_window(&tab_id) else {
                    return;
                };
                let safe_url = safe_notice_url(&url);
                let code = new_window_blocked_code(&reason);
                let detail = sanitize_detail(&reason, "popup");
                self.push_notice(
                    &mut inner,
                    &owner,
                    Some(&tab_id),
                    code,
                    Some(&detail),
                    safe_url.as_ref().map(|_| "openExternal"),
                    safe_url.as_deref(),
                );
            }
            DriverEvent::FindResult {
                tab_id,
                query,
                matches,
                current,
                failed,
            } => {
                let Some(owner) = inner.session.tab_window(&tab_id) else {
                    return;
                };
                let nav_id = inner
                    .session
                    .tab(&tab_id)
                    .map(|tab| tab.nav_id)
                    .unwrap_or(0);
                let delta = FindDelta {
                    tab_id: tab_id.clone(),
                    nav_id,
                    query,
                    matches,
                    current,
                    failed,
                };
                let value = serde_json::to_value(&delta).unwrap_or(serde_json::Value::Null);
                self.push_change(
                    &mut inner,
                    &owner,
                    "find",
                    Some(&tab_id),
                    Some(nav_id),
                    value,
                );
                drop(inner);
                self.flush();
                return;
            }
            DriverEvent::Command { tab_id, command } => {
                let owner = inner
                    .session
                    .tab_window(&tab_id)
                    .unwrap_or_else(|| MAIN_WINDOW.to_string());
                let event = CommandEvent {
                    command,
                    tab_id: Some(tab_id),
                };
                self.push_command(&mut inner, &owner, event);
                drop(inner);
                self.flush();
                return;
            }
            DriverEvent::ProcessTerminated { tab_id } => {
                let Some((group_index, tab_index)) = inner.session.locate_tab(&tab_id) else {
                    return;
                };
                let group_id = inner.session.groups[group_index].id.clone();
                let window = inner.session.groups[group_index].window_label.clone();
                {
                    let tab = &mut inner.session.groups[group_index].tabs[tab_index];
                    tab.phase = TabPhase::Crashed;
                    tab.error = Some(
                        BrowserError::new(ErrorCode::EngineCrashed, true).detail("web-process"),
                    );
                    tab.pending_url = None;
                    tab.view_ready = false;
                    tab.retire_view_epoch();
                }
                inner.session.bump();
                sync_visible_tab(&inner, &window, &group_id, Some(&tab_id));
                self.push_tab_event(&mut inner, &tab_id, &window);
                self.persist_checkpoint(&mut inner, &window);
            }
            _ => {}
        }
        drop(inner);
        self.flush();
    }

    fn record_visit(
        &self,
        inner: &mut Inner,
        window: &str,
        url: &str,
        title: &str,
    ) -> Option<String> {
        let history = inner.history.as_mut()?;
        let generation = history.history_generation().ok()?;
        let recorded = match history.add_visit(url, title, now_ms(), generation) {
            Ok(entry) => entry.map(|entry| entry.id),
            Err(error) => {
                let key_problem = matches!(
                    error.detail_id.as_deref(),
                    Some("key-unavailable") | Some("key-permissions")
                );
                if key_problem && !inner.key_notice_emitted {
                    inner.key_notice_emitted = true;
                    let detail = error
                        .detail_id
                        .clone()
                        .unwrap_or_else(|| "key-unavailable".into());
                    self.push_notice(
                        inner,
                        window,
                        None,
                        "STORAGE_FAILED",
                        Some(&detail),
                        Some("retry"),
                        None,
                    );
                }
                None
            }
        };
        recorded
    }
}
