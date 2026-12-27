//! WebView2 native single-response capture.
//!
//! DownloadStarting has a real operation and sender but no request correlation
//! ID. Resource callbacks, same URL and timing cannot prove the operation's
//! method, headers or redirect chain. Never cancel this response and replay it
//! as GET using those observations. Keep only native operation metadata.

mod engine_ops;

use super::super::super::download::classify::{
    self, DownloadMetadata, DownloadPlan, InterceptionFacts,
};
use super::super::super::download::engine;
use super::super::decide;
use super::super::windows_observation::{Observations, Stage};
use super::PlatformInner;
use super::handlers::{record_stage, take_uri};
use super::view_guard::{current_download_origin, download_origin_valid};
use crate::browser::driver::DriverEvent;
use crate::browser::model::DownloadTransport;
use std::sync::Arc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::core::HSTRING;

pub(super) fn handle_download_starting(
    inner: &Arc<PlatformInner>,
    tab: &str,
    sender: &ICoreWebView2,
    args: &ICoreWebView2DownloadStartingEventArgs,
    events: &Observations,
) {
    let Ok(operation) = (unsafe { args.DownloadOperation() }) else {
        let _ = unsafe { args.SetCancel(true) };
        return;
    };
    if unsafe { args.SetHandled(true) }.is_err() || unsafe { args.SetCancel(true) }.is_err() {
        let _ = unsafe { operation.Cancel() };
        return;
    }
    record_stage(events, Stage::OriginalDownloadSuppressedOnEntry);
    let Some(origin) = current_download_origin(inner, tab, sender) else {
        return;
    };
    let raw = take_uri(|ptr| unsafe { operation.Uri(ptr) });
    let Ok(uri) = decide::validate_target_url(&raw) else {
        // Do not expose an unsafe target or try another network transport.
        inner.emit(origin.wrap_download(DriverEvent::DownloadRejected {
            tab_id: tab.to_string(),
            url: String::new(),
            reason: "unsupported-response".into(),
        }));
        return;
    };
    let raw_path = take_uri(|ptr| unsafe { args.ResultFilePath(ptr) });
    let suggested = std::path::Path::new(&raw_path)
        .file_name()
        .and_then(|name| name.to_str());
    let suggested_name = decide::download_file_name(suggested, &uri);
    let mime = take_uri(|ptr| unsafe { operation.MimeType(ptr) });
    let disposition = take_uri(|ptr| unsafe { operation.ContentDisposition(ptr) });
    let attachment = disposition
        .split(';')
        .next()
        .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("attachment"));
    let mut total = 0i64;
    let _ = unsafe { operation.TotalBytesToReceive(&mut total) };
    let facts = InterceptionFacts {
        method: None,
        request_url: uri.clone(),
        final_url: None,
        status: None,
        content_type: (!mime.trim().is_empty()).then_some(mime),
        request_has_credentials: true, // unavailable, not proof of anonymity
        response_sets_cookie: true,
        has_content_disposition: attachment,
    };
    let metadata = DownloadMetadata {
        size: (total > 0).then_some(total as u64),
        ..Default::default()
    };
    let reject = |reason: &str| {
        if download_origin_valid(inner, tab, Some(sender), &origin) {
            inner.emit(origin.wrap_download(DriverEvent::DownloadRejected {
                tab_id: tab.to_string(),
                url: uri.clone(),
                reason: reason.to_string(),
            }));
        }
    };
    // Unknown status is not an HTTP-success claim. Native engine failure
    // remains terminal; known unsafe/login targets never become an offer.
    if facts.content_type.is_none() || (classify::login_like_url(&uri) && !attachment) {
        reject("unsupported-response");
        return;
    }
    let DownloadPlan::EngineManaged { facts, .. } =
        classify::plan_with_chain_evidence(&facts, None, &metadata, true, false)
    else {
        reject("unsupported-response");
        return;
    };
    let id = uuid::Uuid::new_v4().to_string();
    let Ok(temp) = engine::prepare_engine_temp(&inner.paths, &id) else {
        reject("engine-unavailable");
        return;
    };
    if !download_origin_valid(inner, tab, Some(sender), &origin) {
        let _ = std::fs::remove_file(&temp);
        return;
    }
    // Set the private path even while held and cancelled: the host's default
    // destination must never be presented to an unconfirmed transfer.
    let path = HSTRING::from(temp.to_string_lossy().to_string());
    if unsafe { args.SetResultFilePath(&path) }.is_err() {
        let _ = unsafe { operation.Cancel() };
        reject("engine-unavailable");
        return;
    }
    // Never allow WebView2's default destination. Defer this exact native
    // operation, initially cancelled, until the owner answers its save UI.
    let Ok(deferral) = (unsafe { args.GetDeferral() }) else {
        let _ = unsafe { operation.Cancel() };
        reject("engine-unavailable");
        return;
    };
    engine_ops::register_engine(id.clone(), operation, temp, args.clone(), deferral);
    inner.emit(origin.wrap_download(DriverEvent::DownloadRequested {
        tab_id: tab.to_string(),
        method: facts.method,
        suggested_name,
        size: facts.size,
        mime: facts.mime,
        etag: facts.etag,
        last_modified: facts.last_modified,
        digest_sha256: facts.digest_sha256,
        transport: DownloadTransport::EngineManaged,
        final_url: facts.final_url,
        status: facts.status,
        engine_transfer_id: Some(id),
        url: facts.url,
    }));
    record_stage(events, Stage::OriginalDownloadOffered);
}

pub(super) use engine_ops::{engine_cancel, engine_status};

impl super::PlatformDriver {
    pub fn accept_engine_download(
        &self,
        transfer_id: &str,
    ) -> Result<(), crate::browser::model::BrowserError> {
        let app = self.inner.app().ok_or_else(|| {
            crate::browser::model::BrowserError::unavailable("engine-unavailable")
        })?;
        let id = transfer_id.to_owned();
        super::dispatch_app(&app, self.inner.clone(), move || {
            engine_ops::engine_accept(&id)
        })
    }
}

pub(super) fn engine_cancel_all() {
    for id in engine_ops::engine_ids() {
        engine_ops::engine_cancel(&id);
    }
}

/// All initial decisions are synchronous. Established captures are separate
/// from the view and remain owned by the manager across navigation/close.
pub(super) fn prune_tab(_tab: &str) {}
