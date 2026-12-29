//! One range at a time. A redirect is another authorized request and may
//! never bypass the selected transport, relax the size pin or lose Range.
use super::{
    OrchestrationError, check_cancel, failed, invalid_range, validated_source, wait_cancel,
};
use reqwest::{Client, Response, StatusCode, Url, header};
use std::{path::Path, sync::atomic::AtomicBool};

type Result<T> = std::result::Result<T, OrchestrationError>;

pub(in crate::orchestration) struct Transfer<'a> {
    pub url: &'a str,
    pub dest_path: &'a Path,
    pub partial_path: &'a Path,
    pub expected_sha256: &'a str,
    pub expected_bytes: Option<u64>,
}

#[derive(Clone, Copy)]
pub(in crate::orchestration) enum Step {
    Connecting,
    Downloading,
    Verifying,
}

pub(in crate::orchestration) trait Monitor: Sync {
    fn before_io(&self) -> Result<()> {
        Ok(())
    }
    fn allow_redirect(&self, _next: &Url) -> bool {
        false
    }
    fn progress(&self, _step: Step, _bytes: u64, _restarted: bool) {}
    fn publish(
        &self,
        _identity: &str,
        _modified: std::time::SystemTime,
        rename: &mut dyn FnMut() -> Result<()>,
    ) -> Result<()> {
        rename()
    }
}
impl Monitor for () {}

pub(super) fn checked_total(pinned: Option<u64>, response: Option<u64>) -> Result<Option<u64>> {
    if pinned.zip(response).is_some_and(|(a, b)| a != b) {
        return Err(invalid_range());
    }
    Ok(pinned.or(response))
}

pub(super) async fn fetch(
    client: &Client,
    original: &Url,
    offset: u64,
    cancel: &AtomicBool,
    monitor: &dyn Monitor,
) -> Result<Response> {
    let mut url = original.clone();
    let refuse = || failed("orch.error.downloadRedirect");
    for hop in 0..=3 {
        check_cancel(cancel)?;
        monitor.before_io()?;
        let mut request = client
            .get(url.clone())
            .header(header::ACCEPT_ENCODING, "identity");
        if offset > 0 {
            request = request.header(header::RANGE, format!("bytes={offset}-"));
        }
        let response = tokio::select! {
            biased;
            _ = wait_cancel(cancel) => return Err(super::cancelled_error()),
            r = request.send() => r.map_err(|_|OrchestrationError::new(
                super::ErrorCode::RuntimeUnavailable, true, "orch.error.downloadProxyOrNetFailed"))?
        };
        if !matches!(
            response.status(),
            StatusCode::MOVED_PERMANENTLY
                | StatusCode::FOUND
                | StatusCode::SEE_OTHER
                | StatusCode::TEMPORARY_REDIRECT
                | StatusCode::PERMANENT_REDIRECT
        ) {
            if response
                .headers()
                .get_all(header::CONTENT_ENCODING)
                .iter()
                .any(|v| !v.as_bytes().eq_ignore_ascii_case(b"identity"))
                || response
                    .headers()
                    .get_all(header::CONTENT_RANGE)
                    .iter()
                    .count()
                    > 1
            {
                return Err(invalid_range());
            }
            return Ok(response);
        }
        let mut locations = response.headers().get_all(header::LOCATION).iter();
        let location = locations
            .next()
            .and_then(|v| v.to_str().ok())
            .ok_or_else(refuse)?;
        if hop == 3
            || locations.next().is_some()
            || location.len() > 16384
            || location.contains(['\\', '@'])
            || location.bytes().any(|c| c.is_ascii_control())
        {
            return Err(refuse());
        }
        let next = url.join(location).map_err(|_| refuse())?;
        if !monitor.allow_redirect(&next) || next == url {
            return Err(refuse());
        }
        url = validated_source(next.as_str())?;
    }
    Err(refuse())
}
