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
    failing_uri: &str,
    error: &glib::Error,
) -> bool {
    let epoch = live_document_epoch(runtime, retired);
    let kind = classify_load_failure(error);
    if inner
        .app()
        .is_some_and(|app| app.config().identifier == crate::QA_APP_ID)
    {
        let mut state = runtime.borrow_mut();
        if state.qa_failure_count < 8 {
            state.qa_failure_count += 1;
            log::info!(target: "taomni::qa::browser_events",
                "original GTK load failure: {kind:?} owned={} after_tls={} ordinal={}",
                epoch.is_some(), state.tls_failure_pending, state.qa_failure_count);
        }
    }
    // WebKit's default generates another, engine-authored document when this
    // *already failed* load is not handled. Only the trusted host may show an
    // error. A stale callback may neither render that document nor update Core.
    let Some(view_epoch) = epoch else {
        return true;
    };
    let tls_already_reported = {
        let mut state = runtime.borrow_mut();
        let pending = state.tls_failure_pending;
        state.tls_failure_pending = false;
        state.failed_load = true;
        state.history.clear_selection();
        state.top_method = None;
        state.top_method_known = false;
        state.top_start_url = None;
        state.resource_methods.clear();
        pending
    };
    if tls_already_reported {
        return true;
    }
    let mapped = decide::map_load_failure(kind, inner.route_is_proxy());
    let url = if decide::validate_target_url(failing_uri).is_ok() {
        failing_uri.to_string()
    } else {
        view.uri()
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
    _view: &WebView,
    failing_uri: &str,
    certificate: &gtk::gio::TlsCertificate,
    flags: gtk::gio::TlsCertificateFlags,
) -> bool {
    let Some(view_epoch) = live_document_epoch(runtime, retired) else {
        return false;
    };
    {
        let mut state = runtime.borrow_mut();
        state.failed_load = true;
        state.tls_failure_pending = true;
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
