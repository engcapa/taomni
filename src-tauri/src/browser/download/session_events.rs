//! Core handling for native download events (R08 split out of
//! `session_driver` to keep file sizes bounded): offer creation from
//! `DownloadRequested` with transport validation, engine-hook attachment, and
//! user-facing notices for interception rejections.

use super::super::driver::DriverEvent;
use super::super::model::*;
use super::super::service::{BrowserService, Inner, RouteState};
use super::super::session_driver::safe_notice_url;
use super::DownloadRequest;
use super::engine::EngineHooks;
use super::origin::NativeDownloadBinding;
use std::sync::Arc;

/// Download notices are surfaced to the renderer and system-browser action
/// only needs the origin/path; never expose query strings (one-time tokens,
/// signed URLs) or fragments in the notice payload.
fn safe_download_notice_url(url: &str) -> Option<String> {
    let safe = safe_notice_url(url)?;
    let mut parsed = url::Url::parse(&safe).ok()?;
    parsed.set_query(None);
    parsed.set_fragment(None);
    Some(parsed.to_string())
}

impl BrowserService {
    /// An initial EngineManaged DownloadRequested event that Core drops
    /// (stale view epoch, closed tab, shutdown) must abort the native capture
    /// and private temp unless its transfer id is already represented by an
    /// accepted offer/task (duplicate event / established transfer).
    pub(crate) fn abort_unaccepted_engine_download(&self, inner: &mut Inner, event: &DriverEvent) {
        let DriverEvent::DownloadRequested {
            transport: DownloadTransport::EngineManaged,
            engine_transfer_id: Some(transfer_id),
            ..
        } = event
        else {
            return;
        };
        let known = inner
            .download
            .as_ref()
            .is_some_and(|manager| manager.engine_transfer_known(transfer_id));
        if known {
            return;
        }
        if let Some(driver) = inner.driver.clone() {
            let _ = driver.cancel_engine_download(transfer_id);
        }
        #[cfg(test)]
        inner.test_engine_cancels.push(transfer_id.clone());
    }

    /// Verify queued native intake without synchronously calling the UI thread.
    pub(crate) fn handle_bound_download_event(
        &self,
        inner: &mut Inner,
        binding: Option<&NativeDownloadBinding>,
        event: DriverEvent,
    ) {
        let valid = !inner.down
            && !inner.exiting
            && binding.is_some_and(|binding| {
                let Some(tab) = event.tab_id() else {
                    return false;
                };
                let Some(owner) = inner.session.tab_window(tab) else {
                    return false;
                };
                let Some(driver) = inner.driver.as_ref() else {
                    return false;
                };
                let Ok(route) = inner.admit_network() else {
                    return false;
                };
                binding.matches(
                    driver.download_driver_id(),
                    tab,
                    &owner,
                    &NativeDownloadBinding::route_key(&route),
                )
            });
        if !valid {
            self.abort_unaccepted_engine_download(inner, &event);
            return;
        }
        // Duplicate intake must not create another offer or cancel a capture
        // already owned by an established offer/task.
        if let DriverEvent::DownloadRequested {
            engine_transfer_id: Some(id),
            ..
        } = &event
        {
            if inner
                .download
                .as_ref()
                .is_some_and(|manager| manager.engine_transfer_known(id))
            {
                return;
            }
        }
        self.handle_download_event(inner, event);
    }

    /// Handle one `DownloadRequested` or `DownloadRejected` driver event.
    /// Caller owns the `Inner` guard and flushes after this returns.
    pub(crate) fn handle_download_event(&self, inner: &mut Inner, event: DriverEvent) {
        match event {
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
                transport,
                final_url,
                status,
                engine_transfer_id,
            } => {
                let Some(owner) = inner.session.tab_window(&tab_id) else {
                    if transport == DownloadTransport::EngineManaged {
                        if let (Some(driver), Some(transfer_id)) =
                            (inner.driver.clone(), engine_transfer_id.as_deref())
                        {
                            let _ = driver.cancel_engine_download(transfer_id);
                        }
                    }
                    return;
                };
                let safe_url = safe_download_notice_url(&url);
                // Only a replay-safe managed GET may be replayed; a non-GET or
                // unknown method must never be rewritten to GET. Engine-owned
                // captures keep their native method/identity and are accepted
                // below without any replay.
                if transport == DownloadTransport::ManagedGet && !method.eq_ignore_ascii_case("GET")
                {
                    let code = if method.eq_ignore_ascii_case("POST") {
                        "download-post"
                    } else {
                        "download-blocked"
                    };
                    self.push_notice(
                        inner,
                        &owner,
                        Some(&tab_id),
                        code,
                        Some("non-get-download"),
                        safe_url.as_ref().map(|_| "open-system"),
                        safe_url.as_deref(),
                    );
                    return;
                }
                let Some(manager) = inner.download.clone() else {
                    if transport == DownloadTransport::EngineManaged {
                        if let (Some(driver), Some(transfer_id)) =
                            (inner.driver.clone(), engine_transfer_id.as_deref())
                        {
                            let _ = driver.cancel_engine_download(transfer_id);
                        }
                    }
                    self.push_notice(
                        inner,
                        &owner,
                        Some(&tab_id),
                        "download-blocked",
                        Some("downloads-unavailable"),
                        safe_url.as_ref().map(|_| "open-system"),
                        safe_url.as_deref(),
                    );
                    return;
                };
                if transport == DownloadTransport::EngineManaged {
                    // The native driver is the only owner of engine-managed
                    // captures: expose status/cancel to the download manager.
                    if let Some(driver) = inner.driver.clone() {
                        let status_driver = Arc::clone(&driver);
                        let accept_driver = Arc::clone(&driver);
                        manager.attach_engine(EngineHooks {
                            accept: Arc::new(move |id| accept_driver.accept_engine_download(id)),
                            status: Arc::new(move |id| status_driver.engine_download_status(id)),
                            cancel: Arc::new(move |id| driver.cancel_engine_download(id)),
                        });
                    }
                }
                let route_version = match &inner.route {
                    RouteState::Ready(route) => Some(route.version.clone()),
                    _ => None,
                };
                // Non-GET / invalid URL requests are filtered by the driver
                // before reaching here; manager still validates defensively.
                let request = DownloadRequest {
                    tab_id: tab_id.clone(),
                    url,
                    method,
                    suggested_name,
                    size,
                    mime,
                    etag,
                    last_modified,
                    digest_sha256,
                    transport,
                    final_url,
                    status,
                    engine_transfer_id: engine_transfer_id.clone(),
                    route_version,
                };
                // Only the Linux Core link command can currently emit this
                // transport. Its digest comes from the zero-hop response.
                match manager.create_offer_with_policy(
                    request,
                    &owner,
                    cfg!(target_os = "linux") && transport == DownloadTransport::ManagedGet,
                ) {
                    Ok(_) => {}
                    Err(error) => {
                        // An engine capture with no offer must be aborted and
                        // its private temp removed; no task/artifact exists.
                        if transport == DownloadTransport::EngineManaged {
                            if let (Some(driver), Some(transfer_id)) =
                                (inner.driver.clone(), engine_transfer_id.as_deref())
                            {
                                let _ = driver.cancel_engine_download(transfer_id);
                            }
                        }
                        let code = match error.detail_id.as_deref() {
                            Some("download-pending-limit") => "download-pending-limit",
                            Some("auth-required")
                                if transport == DownloadTransport::EngineManaged =>
                            {
                                "download-auth-required"
                            }
                            Some("login-page") if transport == DownloadTransport::EngineManaged => {
                                "download-login-page"
                            }
                            _ if transport == DownloadTransport::EngineManaged => {
                                "download-unsupported"
                            }
                            _ => "download-blocked",
                        };
                        // Every rejection keeps a return-to-origin action: the
                        // browser tab stays on the site and the notice opens
                        // it in the system browser instead of re-issuing the
                        // non-replayable request here.
                        let action = safe_url.as_ref().map(|_| "open-system");
                        self.push_notice(
                            inner,
                            &owner,
                            Some(&tab_id),
                            code,
                            error.detail_id.as_deref(),
                            action,
                            safe_url.as_deref(),
                        );
                    }
                }
            }
            DriverEvent::DownloadRejected {
                tab_id,
                url,
                reason,
            } => {
                let Some(owner) = inner.session.tab_window(&tab_id) else {
                    return;
                };
                let safe_url = safe_download_notice_url(&url);
                let code = match reason.as_str() {
                    "engine-consent-unsupported" => "engine-consent-unsupported",
                    "auth-required" => "download-auth-required",
                    "login-page" => "download-login-page",
                    "post" | "non-get" => "download-post",
                    _ => "download-unsupported",
                };
                self.push_notice(
                    inner,
                    &owner,
                    Some(tab_id.as_str()),
                    code,
                    Some(reason.as_str()),
                    safe_url.as_ref().map(|_| "open-system"),
                    safe_url.as_deref(),
                );
                return;
            }
            _ => {}
        }
    }
}
