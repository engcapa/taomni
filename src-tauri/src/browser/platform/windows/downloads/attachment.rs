//! WebView2 can omit WebResourceResponseReceived for an attachment.
//! Only the original DownloadOperation may supply the bytes in this case.
use super::{
    DownloadMetadata, InterceptionFacts, OBSERVATION_FRESHNESS, OBSERVATIONS, PendingDownload,
};
use crate::browser::download::observation::RedirectTargetEvidence;

pub(super) fn capture(entry: &PendingDownload) -> Option<(InterceptionFacts, DownloadMetadata)> {
    let request = entry.request_fact.as_ref()?;
    let absent = OBSERVATIONS.with(|state| {
        let state = state.borrow();
        state.response_absent(
            &entry.tab,
            &entry.origin,
            &entry.operation_key,
            entry.started_at_ms,
            OBSERVATION_FRESHNESS,
        ) && state.redirect_target_evidence(&entry.tab, &entry.origin, &entry.operation_key)
            == RedirectTargetEvidence::NotTarget
    });
    if !absent || entry.request_unknown || !entry.operation_content_disposition {
        return None;
    }
    let mime = entry.operation_mime.as_deref()?;
    if !mime.eq_ignore_ascii_case("application/octet-stream") {
        return None;
    }
    let facts = InterceptionFacts {
        method: request.method.clone(),
        request_url: entry.operation_uri.clone(),
        final_url: None,
        status: None,
        content_type: Some(mime.to_owned()),
        request_has_credentials: request.has_credentials,
        response_sets_cookie: false,
        has_content_disposition: true,
    };
    let metadata = DownloadMetadata {
        size: entry.operation_size,
        ..Default::default()
    };
    Some((facts, metadata))
}
