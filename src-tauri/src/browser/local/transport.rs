//! Per-token, proxy-resolved GET transport. WebViews never connect directly;
//! every remote resource must pass through the local `_net/` capability and
//! this strict client. Session revocation cancels queued/connect/stream awaits
//! and drops responses.
use super::PreviewContext;
use super::{document, rewrite};
use crate::browser::policy::is_reserved_address;
use crate::proxy::ResolvedProxy;
use crate::viewer::network::{resource_client, validate_url};
use base64::Engine;
use futures::StreamExt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub(crate) const MAX_RESOURCE: u64 = 32 * 1024 * 1024;
pub(crate) const SESSION_BUDGET: u64 = 128 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
const REQUEST_BUDGET: u64 = 512;
const MAX_CONCURRENCY: usize = 4;

/// Shared resource URL validation: credentialless HTTP(S), no application
/// internal/reserved endpoints and never this process's loopback listener.
pub(crate) fn validate_resource_url(value: &str) -> Result<url::Url, String> {
    let url = validate_url(value)?;
    if is_reserved_address(&url) {
        return Err("permission: Reserved application address is not allowed".into());
    }
    Ok(url)
}

pub(crate) fn resource_url(value: &str, ctx: &PreviewContext) -> Result<String, String> {
    let url = validate_resource_url(value)?;
    Ok(format!(
        "{}_net/{}",
        ctx.url_root(),
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(url.as_str())
    ))
}

pub(crate) struct Network {
    client: reqwest::Client,
    via_proxy: bool,
    pub(crate) development_origin: Option<String>,
    pub cancel: CancellationToken,
    permits: tokio::sync::Semaphore,
    bytes: AtomicU64,
    requests: AtomicU64,
    max_resource: u64,
    session_budget: u64,
    request_budget: u64,
}

impl Network {
    pub(crate) fn new(proxy: Option<&ResolvedProxy>) -> Result<Self, String> {
        Self::with_limits(proxy, MAX_RESOURCE, SESSION_BUDGET, REQUEST_BUDGET)
    }

    pub(crate) fn with_limits(
        proxy: Option<&ResolvedProxy>,
        max_resource: u64,
        session_budget: u64,
        request_budget: u64,
    ) -> Result<Self, String> {
        Ok(Self {
            client: resource_client(proxy, reqwest::redirect::Policy::none())?,
            via_proxy: proxy.is_some(),
            development_origin: None,
            cancel: CancellationToken::new(),
            permits: tokio::sync::Semaphore::new(MAX_CONCURRENCY),
            bytes: AtomicU64::new(0),
            requests: AtomicU64::new(0),
            max_resource,
            session_budget,
            request_budget,
        })
    }

    pub(super) fn renew(&self) -> Self {
        self.with_origin(None)
    }

    pub(crate) fn with_origin(&self, development_origin: Option<String>) -> Self {
        Self {
            client: self.client.clone(),
            via_proxy: self.via_proxy,
            development_origin,
            cancel: CancellationToken::new(),
            permits: tokio::sync::Semaphore::new(MAX_CONCURRENCY),
            bytes: AtomicU64::new(self.bytes.load(Ordering::Relaxed)),
            requests: AtomicU64::new(self.requests.load(Ordering::Relaxed)),
            max_resource: self.max_resource,
            session_budget: self.session_budget,
            request_budget: self.request_budget,
        }
    }
    pub(crate) fn cancel(&self) {
        self.cancel.cancel();
    }

    pub(crate) async fn fetch(
        &self,
        encoded: &str,
        ctx: &PreviewContext,
    ) -> Result<(Vec<u8>, String), String> {
        let _permit = tokio::select! {
            biased;
            _ = self.cancel.cancelled() => return Err("permission: HTML session was closed".into()),
            permit = self.permits.acquire() => permit.map_err(|_| "permission: Network queue closed")?,
        };
        if self.requests.fetch_add(1, Ordering::Relaxed) >= self.request_budget {
            return Err("too_large: HTML session request budget exhausted".into());
        }
        let url = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| "permission: Invalid network resource token")?;
        let url = std::str::from_utf8(&url).map_err(|_| "permission: Invalid network URL")?;
        let mut url = validate_resource_url(url)?;
        let operation = async {
            for redirect in 0..=MAX_REDIRECTS {
                let admitted = super::network_scope::client(
                    &url,
                    self.via_proxy,
                    &self.client,
                    self.development_origin.as_deref(),
                )
                .await?;
                // Fresh request: no browser cookies, credentials, Origin, auth,
                // Referer, request headers or user agent identity forwarded.
                let response = admitted.get(url.clone()).send().await.map_err(|_| {
                    "permission: HTML request failed; check the selected proxy and resource URL"
                        .to_string()
                })?;
                if response.status().is_redirection() {
                    if redirect == MAX_REDIRECTS {
                        return Err("permission: Too many HTML resource redirects".into());
                    }
                    let location = response
                        .headers()
                        .get(reqwest::header::LOCATION)
                        .and_then(|value| value.to_str().ok())
                        .ok_or("permission: Invalid HTML resource redirect")?;
                    url = validate_resource_url(
                        url.join(location)
                            .map_err(|_| "permission: Invalid HTML redirect URL")?
                            .as_str(),
                    )?;
                    continue;
                }
                if !response.status().is_success() {
                    return Err(format!(
                        "permission: HTML resource returned HTTP {}",
                        response.status().as_u16()
                    ));
                }
                if response
                    .content_length()
                    .is_some_and(|size| size > self.max_resource)
                {
                    return Err("too_large: Network resource exceeds 32 MiB".into());
                }
                let mime = response
                    .headers()
                    .get(reqwest::header::CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or("application/octet-stream")
                    .to_string();
                let mut stream = response.bytes_stream();
                let mut bytes = Vec::new();
                while let Some(chunk) = stream.next().await {
                    let chunk = chunk.map_err(|_| "permission: HTML response stream failed")?;
                    if bytes.len() as u64 + chunk.len() as u64 > self.max_resource {
                        return Err("too_large: Network resource exceeds 32 MiB".into());
                    }
                    let total = self.bytes.fetch_add(chunk.len() as u64, Ordering::Relaxed)
                        + chunk.len() as u64;
                    if total > self.session_budget {
                        self.cancel.cancel();
                        return Err(
                            "too_large: HTML session exceeded 128 MiB network budget".into()
                        );
                    }
                    bytes.extend_from_slice(&chunk);
                }
                let essence = mime
                    .split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                let (bytes, mime) = match essence.as_str() {
                    "text/css" => {
                        let text = std::str::from_utf8(&bytes)
                            .map_err(|_| "binary: Remote CSS must be UTF-8")?;
                        (
                            rewrite::css(text, Some(&url), ctx)?.into_bytes(),
                            "text/css; charset=utf-8".into(),
                        )
                    }
                    "text/html" | "application/xhtml+xml" => (
                        document::document_with_base(&bytes, ctx, Some(&url))?,
                        "text/html; charset=utf-8".into(),
                    ),
                    _ => (bytes, mime),
                };
                return Ok((bytes, mime));
            }
            unreachable!()
        };
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => Err("permission: HTML session was closed".into()),
            result = tokio::time::timeout(Duration::from_secs(20), operation) =>
                result.map_err(|_| "permission: HTML resource timed out".to_string())?,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_urls_are_token_scoped_and_validate_before_encoding() {
        let ctx = PreviewContext::new("0123456789abcdef0123456789abcdef", "n", true, true);
        let encoded = resource_url("https://example.com/a.css#frag", &ctx).unwrap();
        assert!(encoded.starts_with(&ctx.url_root()));
        assert!(encoded.contains("_net/"));
        let payload = encoded.rsplit("_net/").next().unwrap();
        let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(payload)
            .unwrap();
        assert_eq!(
            String::from_utf8(decoded).unwrap(),
            "https://example.com/a.css"
        );
        for rejected in [
            "http://user:pass@example.com/a",
            "http://taomni-preview.localhost/a",
            "http://ipc.localhost/a",
            "http://tauri.localhost/a",
            "http://169.254.169.254/latest/meta-data",
            "http://metadata.google.internal/x",
            "file:///etc/passwd",
            "http://127.0.0.1:9/ok",
        ] {
            if rejected == "http://127.0.0.1:9/ok" {
                assert!(resource_url(rejected, &ctx).is_ok());
            } else {
                assert!(resource_url(rejected, &ctx).is_err(), "{rejected}");
            }
        }
        assert!(
            resource_url(
                &format!("{}/secret", crate::viewer::loopback::origin()),
                &ctx
            )
            .is_err()
        );
    }
}
