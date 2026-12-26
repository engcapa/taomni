//! Failed main-frame loads are displayed only by the trusted shell. Never
//! permit a failed certificate or render a second, engine-owned error document.
use super::*;
use crate::browser::platform::linux::certificate;

pub(super) fn handle_load_failed(
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    retired: &Rc<Cell<bool>>,
    view: &WebView,
    event: LoadEvent,
    failing_uri: &str,
    error: &glib::Error,
) -> bool {
    let epoch = live_document_epoch(runtime, retired);
    let kind = classify_load_failure(error);
    let active_uri = view.uri();
    let missing = active_uri.as_ref().is_none_or(|active| active.is_empty());
    if inner
        .app()
        .is_some_and(|app| app.config().identifier == crate::QA_APP_ID)
    {
        let mut state = runtime.borrow_mut();
        if state.qa_failure_count < 8 {
            state.qa_failure_count += 1;
            log::info!(target: "taomni::qa::browser_events",
                "original GTK load failure: {kind:?} owned={} after_tls={} ordinal={} phase={event:?} missing_active_uri={missing}",
                epoch.is_some(), state.tls_failure_pending, state.qa_failure_count);
        }
    }
    // WebKit's default generates another, engine-authored document when this
    // *already failed* load is not handled. Only the trusted host may show an
    // error. A stale callback may neither render that document nor update Core.
    let Some(view_epoch) = epoch else {
        if event == LoadEvent::Started
            && missing
            && let Some(queued_epoch) = live_epoch(runtime, retired)
        {
            let ViewRuntime {
                pending_nav,
                main_document,
                ..
            } = &mut *runtime.borrow_mut();
            if let Some(target) = explicit_get(pending_nav.as_ref()) {
                // A distinct, known older provisional target can finish
                // before the current explicit load starts; publish nothing.
                main_document.retired_failure(queued_epoch, target, failing_uri);
            }
        }
        return true;
    };
    let tls_already_handled = {
        let mut state = runtime.borrow_mut();
        let pending = state.tls_failure_pending;
        state.tls_failure_pending = false;
        state.failed_load = true;
        if !finish_provisional(
            &mut state,
            view_epoch,
            event == LoadEvent::Started,
            failing_uri,
            missing,
        ) {
            return true;
        }
        state.history.clear_selection();
        state.top_method = None;
        state.top_method_known = false;
        state.top_start_url = None;
        state.resource_methods.clear();
        pending
    };
    if tls_already_handled {
        return true;
    }
    let mapped = decide::map_load_failure(kind, inner.route_is_proxy());
    let url = if decide::validate_target_url(failing_uri).is_ok() {
        failing_uri.to_string()
    } else {
        active_uri
            .map(|value| value.to_string())
            .unwrap_or_default()
    };
    emit_view_event(
        inner,
        view_epoch,
        DriverEvent::LoadFailed {
            tab_id: tab_id.to_string(),
            url,
            is_main_frame: true,
            error: mapped,
        },
    );
    true
}

pub(super) fn handle_tls_failure(
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    retired: &Rc<Cell<bool>>,
    view: &WebView,
    failing_uri: &str,
    certificate: &gtk::gio::TlsCertificate,
    flags: gtk::gio::TlsCertificateFlags,
) -> bool {
    let Some(view_epoch) = live_document_epoch(runtime, retired) else {
        return false;
    };
    let missing = view.uri().is_none_or(|active| active.is_empty());
    {
        let mut state = runtime.borrow_mut();
        state.failed_load = true;
        state.tls_failure_pending = true;
        // WebKit emits this signal for a failed provisional load, before its
        // generic STARTED failure callback. Never change certificate policy.
        if !finish_provisional(&mut state, view_epoch, true, failing_uri, missing) {
            return false;
        }
    }
    let url = if decide::validate_target_url(failing_uri).is_ok() {
        failing_uri.to_string()
    } else {
        String::new()
    };
    let names = certificate::certificate_names(certificate, "rejected");
    let mut error = decide::map_load_failure(LoadFailureKind::Tls, inner.route_is_proxy())
        .detail(certificate::failure_detail(flags));
    error.certificate = Some(crate::browser::model::FailedCertificate {
        subject: names.subject,
        issuer: names.issuer,
    });
    // Never ignore a certificate/TLS error: no `allow_tls_certificate_for_host`
    // exception is ever registered, and no HTTP downgrade is attempted.
    emit_view_event(
        inner,
        view_epoch,
        DriverEvent::LoadFailed {
            tab_id: tab_id.to_string(),
            url,
            is_main_frame: true,
            error,
        },
    );
    // Return false so the default handler also fails the load (the follow-up
    // `load-failed` is suppressed by `tls_failure_pending` above).
    false
}

fn finish_provisional(
    state: &mut ViewRuntime,
    epoch: u64,
    provisional: bool,
    failing_uri: &str,
    missing: bool,
) -> bool {
    let awaiting_exact = missing && state.main_document.absent_observation(epoch, "", false);
    if state
        .main_document
        .failed(epoch, provisional, failing_uri, missing)
    {
        // No committed document survived to own native actions or the exact
        // pending address grant. Only the already selected failure is emitted.
        state.active_epoch = None;
        state.document_guard.development_origin = Default::default();
        true
    } else {
        // Never attribute another navigation's error to an absent address we
        // were holding for the exact request. FINISHED still handles it safely.
        !awaiting_exact
    }
}

/// WebKit can commit a final HTTP 407 after proxy authentication is
/// cancelled. Only a proxied main resource at COMMITTED is evidence here.
/// The initial challenge, subresource requests and origin 401s are separate.
pub(super) fn proxy_commit_failure(
    state: &mut ViewRuntime,
    epoch: u64,
    tab_id: &str,
    url: &str,
    status: Option<u32>,
) -> Option<DriverEvent> {
    if status != Some(407) || state.view_epoch != epoch || state.active_epoch != Some(epoch) {
        return None;
    }
    // Quarantine before stop_loading can synchronously publish FINISHED.
    // Retry creates a new physical view with the current route binding.
    state.document_guard.quarantine()?;
    state.active_epoch = None;
    state.failed_load = true;
    state.history.clear_selection();
    Some(DriverEvent::LoadFailed {
        tab_id: tab_id.into(),
        url: url.into(),
        is_main_frame: true,
        error: decide::map_load_failure(LoadFailureKind::Proxy, true),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::model::ErrorCode;

    #[test]
    fn only_a_current_committed_proxy_challenge_fails_and_suppresses_finished() {
        let runtime = Rc::new(RefCell::new(ViewRuntime::new("main", 1.0, 5)));
        let retired = Rc::new(Cell::new(false));
        runtime.borrow_mut().active_epoch = Some(5);
        let url = "https://example.test/path";
        let commit = |epoch, status| {
            proxy_commit_failure(&mut runtime.borrow_mut(), epoch, "tab", url, status)
        };
        for status in [None, Some(200), Some(401), Some(403), Some(502)] {
            assert!(commit(5, status).is_none());
        }
        assert!(commit(4, Some(407)).is_none());
        assert_eq!(live_document_epoch(&runtime, &retired), Some(5));
        let Some(DriverEvent::LoadFailed {
            url: failed,
            error,
            is_main_frame: true,
            ..
        }) = commit(5, Some(407))
        else {
            panic!("expected a proxy error for the main resource");
        };
        assert_eq!(failed, url);
        assert_eq!(error.code, ErrorCode::ProxyFailed);
        assert!(error.retryable);
        assert_eq!(live_epoch(&runtime, &retired), None);
        assert!(commit(5, Some(407)).is_none());
    }
}
