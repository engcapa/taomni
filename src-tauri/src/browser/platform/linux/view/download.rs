//! Download interception for the profile WebContext: cancel the engine
//! download immediately and emit `DownloadRequested` with request/response
//! metadata (see `docs-feature/desktop-browser-design.md` §7).

use super::super::super::decide;
use super::super::PlatformInner;
use super::super::state::emit_event;
use crate::browser::driver::DriverEvent;
use std::sync::Arc;
use webkit2gtk::glib::object::ObjectType;
use webkit2gtk::*;

// ---------------------------------------------------------------------------
// Downloads (WebContext signal)
// ---------------------------------------------------------------------------

/// Connect `download-started` on the profile context. Every engine download is
/// cancelled immediately so WebKit never writes into its default directory; the
/// request/response metadata is emitted as `DownloadRequested` for Core's
/// time-limited offer and managed transfer (or rejected as a non-GET download).
pub(crate) fn connect_download_handler(context: &WebContext, inner: &Arc<PlatformInner>) {
    let inner = inner.clone();
    context.connect_download_started(move |_context, download| {
        handle_download_started(&inner, download);
    });
}

fn handle_download_started(inner: &Arc<PlatformInner>, download: &Download) {
    let request = download.request();
    let response = download.response();
    let web_view_key = download.web_view().map(|view| view.as_ptr() as usize);
    // Cancel first: the engine must not create or write any file before Core
    // has chosen a destination and explicitly started a managed transfer.
    download.cancel();

    let tab_id = web_view_key
        .and_then(|key| {
            inner
                .view_keys
                .lock()
                .ok()
                .and_then(|keys| keys.get(&key).cloned())
        })
        .or_else(|| inner.last_active_tab());
    let Some(tab_id) = tab_id else {
        return;
    };

    let uri = request
        .as_ref()
        .and_then(|request| request.uri())
        .map(|value| value.to_string())
        .unwrap_or_default();
    let method = request
        .as_ref()
        .and_then(|request| request.http_method())
        .map(|value| value.to_ascii_uppercase())
        .unwrap_or_else(|| "GET".to_string());

    // Only validated HTTP(S) non-reserved targets are offered to Core (a
    // non-GET method is still forwarded so Core/download can block it with an
    // explanation; it is never rewritten to GET).
    let Ok(url) = decide::validate_target_url(&uri) else {
        emit_event(
            inner,
            DriverEvent::PermissionDenied {
                tab_id,
                kind: "download".to_string(),
            },
        );
        return;
    };

    let headers = response
        .as_ref()
        .and_then(|response| response.http_headers());
    let header = |name: &str| -> Option<String> {
        headers
            .as_ref()
            .and_then(|headers| headers.one(name))
            .map(|value| value.to_string())
    };
    let etag = header("ETag");
    let last_modified = header("Last-Modified");
    let digest_sha256 = header("Digest")
        .as_deref()
        .and_then(decide::parse_digest_sha256)
        .or_else(|| {
            header("Content-Digest")
                .as_deref()
                .and_then(decide::parse_digest_sha256)
        })
        .or_else(|| {
            header("Repr-Digest")
                .as_deref()
                .and_then(decide::parse_digest_sha256)
        });
    let size = header("Content-Length")
        .as_deref()
        .and_then(|value| decide::parse_content_length(Some(value)))
        .or_else(|| {
            response
                .as_ref()
                .map(|response| response.content_length())
                .filter(|value| *value > 0)
        });
    let mime = response
        .as_ref()
        .and_then(|response| response.mime_type())
        .map(|value| value.to_string());
    let suggested = response
        .as_ref()
        .and_then(|response| response.suggested_filename())
        .map(|value| value.to_string());
    let suggested_name = decide::download_file_name(suggested.as_deref(), &url);

    emit_event(
        inner,
        DriverEvent::DownloadRequested {
            tab_id,
            url,
            method,
            suggested_name,
            size,
            mime,
            etag,
            last_modified,
            digest_sha256,
        },
    );
}
