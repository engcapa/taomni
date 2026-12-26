//! Response header parsing, route-bound HTTP client construction and safe
//! error mapping for managed browser downloads.
//!
//! Nothing here records URLs, query strings or native error text: callers only
//! see mapped [`BrowserError`] values with stable `detail_id` identifiers.

use super::super::model::{BrowserError, ErrorCode};
use super::super::network::{ResolvedEgress, apply_to_builder};
use super::super::policy;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use reqwest::header::{
    CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, ETAG, HeaderMap, LAST_MODIFIED,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) const MAX_REDIRECT_HOPS: usize = 10;
const MAX_HEADER_TEXT: usize = 512;

fn failure(code: ErrorCode, retryable: bool, detail: &str) -> BrowserError {
    BrowserError::new(code, retryable).detail(detail)
}

/// Build the managed GET client for one resolved route. Direct mode explicitly
/// disables environment/system proxy discovery through `apply_to_builder`; an
/// explicit proxy never silently turns into a direct connection.
pub(crate) fn build_client(
    route: &ResolvedEgress,
    forbid_redirects: bool,
) -> Result<(reqwest::Client, RedirectGuard), BrowserError> {
    let guard = RedirectGuard::default();
    let policy_guard = guard.clone();
    // Count followed redirects ourselves so the limit is exactly 10 hops
    // regardless of how `Attempt::previous` indexes the chain.
    let followed = Arc::new(AtomicUsize::new(0));
    let policy_followed = Arc::clone(&followed);
    let redirect_policy = reqwest::redirect::Policy::custom(move |attempt| {
        if forbid_redirects {
            policy_guard.reject("redirect-denied");
            return attempt.stop();
        }
        if policy_followed.load(Ordering::Acquire) >= MAX_REDIRECT_HOPS {
            policy_guard.reject("redirect-limit");
            return attempt.stop();
        }
        match redirect_target_allowed(attempt.url()) {
            Ok(()) => {
                policy_followed.fetch_add(1, Ordering::AcqRel);
                attempt.follow()
            }
            Err(reason) => {
                policy_guard.reject(reason);
                attempt.stop()
            }
        }
    });
    let builder = reqwest::Client::builder()
        .tls_backend_preconfigured(tls_config()?)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .no_zstd()
        .redirect(redirect_policy)
        .user_agent(user_agent());
    let builder = if forbid_redirects {
        builder.retry(reqwest::retry::never())
    } else {
        builder
    };
    let builder = apply_to_builder(builder, route)?;
    let client = builder
        .build()
        .map_err(|_| failure(ErrorCode::Unavailable, true, "client-build"))?;
    Ok((client, guard))
}

/// Same platform-verifier TLS setup as module downloads so HTTPS origins use
/// the operating system trust store rather than a bundled root list.
fn tls_config() -> Result<rustls::ClientConfig, BrowserError> {
    use rustls_platform_verifier::BuilderVerifierExt;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| failure(ErrorCode::TlsFailed, false, "tls-config"))?
        .with_platform_verifier()
        .map_err(|_| failure(ErrorCode::TlsFailed, false, "tls-config"))?
        .with_no_client_auth();
    Ok(config)
}

fn user_agent() -> String {
    format!(
        "Mozilla/5.0 (compatible; Taomni/{}; managed-download)",
        env!("CARGO_PKG_VERSION")
    )
}

fn redirect_target_allowed(url: &reqwest::Url) -> Result<(), &'static str> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("redirect-scheme");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("redirect-credentials");
    }
    if policy::is_reserved_address(url) {
        return Err("redirect-reserved");
    }
    Ok(())
}

/// Remembers why the redirect policy stopped following a chain so the caller
/// can map a remaining 3xx response to a deterministic error.
#[derive(Debug, Clone, Default)]
pub(crate) struct RedirectGuard {
    reason: Arc<Mutex<Option<&'static str>>>,
}

impl RedirectGuard {
    fn reject(&self, reason: &'static str) {
        if let Ok(mut slot) = self.reason.lock() {
            *slot = Some(reason);
        }
    }

    pub(crate) fn take_reason(&self) -> Option<&'static str> {
        self.reason.lock().ok().and_then(|mut slot| slot.take())
    }
}

/// Normalized response metadata used for resume identity checks. `digest`
/// carries a malformed `sha-256` value as an error instead of guessing; other
/// unsupported digest algorithms are ignored.
#[derive(Debug, Clone)]
pub(crate) struct HeaderMeta {
    pub etag: Option<String>,
    pub strong_etag: Option<String>,
    pub last_modified: Option<String>,
    pub content_type: Option<String>,
    /// `None` for absent/`identity`; otherwise the lowercased coding list.
    pub content_encoding: Option<String>,
    pub digest_sha256: Result<Option<String>, BrowserError>,
}

pub(crate) fn read_headers(headers: &HeaderMap) -> HeaderMeta {
    let etag = header_text(headers, &ETAG);
    let strong_etag = etag
        .as_deref()
        .filter(|tag| is_strong_etag(tag))
        .map(str::to_owned);
    HeaderMeta {
        etag,
        strong_etag,
        last_modified: header_text(headers, &LAST_MODIFIED),
        content_type: header_text(headers, &CONTENT_TYPE),
        content_encoding: normalized_encoding(headers),
        digest_sha256: read_digest_sha256(headers),
    }
}

fn header_text(headers: &HeaderMap, name: &reqwest::header::HeaderName) -> Option<String> {
    let value = headers.get(name)?.to_str().ok()?.trim();
    if value.is_empty() {
        return None;
    }
    Some(value.chars().take(MAX_HEADER_TEXT).collect())
}

fn normalized_encoding(headers: &HeaderMap) -> Option<String> {
    let mut values = Vec::new();
    for value in headers.get_all(CONTENT_ENCODING) {
        let Ok(text) = value.to_str() else {
            return Some("invalid".into());
        };
        for part in text.split(',') {
            let part = part.trim().to_ascii_lowercase();
            if !part.is_empty() && part != "identity" {
                values.push(part);
            }
        }
    }
    if values.is_empty() {
        None
    } else {
        Some(values.join(","))
    }
}

/// Strong entity tags per RFC 9110: quoted, no `W/` prefix, no embedded quote.
pub(crate) fn is_strong_etag(value: &str) -> bool {
    let bytes = value.as_bytes();
    (2..=1024).contains(&bytes.len())
        && bytes[0] == b'"'
        && bytes[bytes.len() - 1] == b'"'
        && bytes[1..bytes.len() - 1].iter().all(|byte| *byte != b'"')
}

/// Content type comparison ignores parameters such as `; charset=utf-8`.
pub(crate) fn same_content_type(left: &str, right: &str) -> bool {
    let essence = |value: &str| {
        value
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase()
    };
    essence(left) == essence(right)
}

/// Parse a `Content-Length` header. Invalid or duplicate conflicting values
/// yield `None`; the response body length is still checked against totals.
pub(crate) fn content_length(headers: &HeaderMap) -> Option<u64> {
    let mut values = headers.get_all(CONTENT_LENGTH).iter();
    let first = values.next()?;
    let first = parse_u64(first.to_str().ok()?.trim())?;
    if values.next().is_some() {
        return None;
    }
    Some(first)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContentRange {
    /// `bytes start-end/total` (`total` is `None` for `*`).
    Range {
        start: u64,
        end: u64,
        total: Option<u64>,
    },
    /// `bytes */total` sent with 416.
    Unsatisfied { total: Option<u64> },
}

impl ContentRange {
    pub(crate) fn len(self) -> Option<u64> {
        match self {
            Self::Range { start, end, .. } => Some(end.saturating_sub(start).saturating_add(1)),
            Self::Unsatisfied { .. } => None,
        }
    }
}

/// Parse `Content-Range` (RFC 9110 §14.4). Anything not exactly in the
/// `bytes` unit form is rejected rather than partially interpreted.
pub(crate) fn parse_content_range(value: &str) -> Option<ContentRange> {
    let value = value.trim();
    let rest = value
        .strip_prefix("bytes ")
        .or_else(|| value.strip_prefix("bytes  "))?;
    let rest = rest.trim();
    let (range, total) = rest.split_once('/')?;
    let total = if total.trim() == "*" {
        None
    } else {
        Some(parse_u64(total.trim())?)
    };
    let range = range.trim();
    if range == "*" {
        return Some(ContentRange::Unsatisfied { total });
    }
    let (start, end) = range.split_once('-')?;
    let start = parse_u64(start.trim())?;
    let end = parse_u64(end.trim())?;
    if end < start {
        return None;
    }
    if let Some(total) = total {
        if total == 0 || end >= total {
            return None;
        }
    }
    Some(ContentRange::Range { start, end, total })
}

fn parse_u64(value: &str) -> Option<u64> {
    if value.is_empty() || value.len() > 20 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

/// Parse `Content-Digest` (RFC 9530) and legacy `Digest` (RFC 3230) `sha-256`
/// values into lowercase hex. A malformed `sha-256` value is an error; absent
/// or unsupported algorithms are not an error.
pub(crate) fn read_digest_sha256(headers: &HeaderMap) -> Result<Option<String>, BrowserError> {
    let mut found: Option<String> = None;
    for (name, structured) in [("content-digest", true), ("digest", false)] {
        for raw in headers.get_all(name) {
            let Ok(text) = raw.to_str() else {
                return Err(failure(ErrorCode::IntegrityFailed, false, "digest-invalid"));
            };
            match parse_digest_header(text, structured) {
                Err(()) => {
                    return Err(failure(ErrorCode::IntegrityFailed, false, "digest-invalid"));
                }
                Ok(None) => {}
                Ok(Some(digest)) => {
                    if let Some(existing) = &found {
                        if existing != &digest {
                            return Err(failure(
                                ErrorCode::IntegrityFailed,
                                false,
                                "digest-conflict",
                            ));
                        }
                    } else {
                        found = Some(digest);
                    }
                }
            }
        }
    }
    Ok(found)
}

fn parse_digest_header(text: &str, structured: bool) -> Result<Option<String>, ()> {
    let mut found: Option<String> = None;
    for member in text.split(',') {
        let member = member.trim();
        if member.is_empty() {
            continue;
        }
        let Some((algorithm, raw_value)) = member.split_once('=') else {
            continue;
        };
        let algorithm = algorithm.trim().trim_matches('"').to_ascii_lowercase();
        if algorithm != "sha-256" {
            continue;
        }
        let mut value = raw_value.trim();
        if let Some((head, _params)) = value.split_once(';') {
            value = head.trim();
        }
        let value = value.trim_matches('"').trim();
        let decoded = if structured && value.starts_with(':') {
            // Structured field byte sequence: `:base64:`.
            let inner = value
                .strip_prefix(':')
                .and_then(|rest| rest.strip_suffix(':'))
                .ok_or(())?;
            decode_sha256(inner.trim())?
        } else {
            decode_sha256(value)?
        };
        match &found {
            Some(existing) if existing != &decoded => return Err(()),
            Some(_) => {}
            None => found = Some(decoded),
        }
    }
    Ok(found)
}

fn decode_sha256(raw: &str) -> Result<String, ()> {
    if raw.is_empty() {
        return Err(());
    }
    if raw.len() == 64 && raw.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Ok(raw.to_ascii_lowercase());
    }
    for engine in [&STANDARD, &STANDARD_NO_PAD, &URL_SAFE, &URL_SAFE_NO_PAD] {
        if let Ok(bytes) = engine.decode(raw) {
            if bytes.len() == 32 {
                return Ok(hex::encode(bytes));
            }
        }
    }
    Err(())
}

/// Normalize a digest reported by the native driver. Unlike response headers
/// an invalid driver hint is ignored (returns `None`) so a download is not
/// falsely marked as verified.
pub(crate) fn normalize_digest_hint(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((algorithm, value)) = trimmed.split_once('=') {
        if algorithm
            .trim()
            .trim_matches('"')
            .eq_ignore_ascii_case("sha-256")
        {
            let value = value.trim().trim_matches('"').trim();
            let value = value
                .strip_prefix(':')
                .and_then(|rest| rest.strip_suffix(':'))
                .unwrap_or(value);
            return decode_sha256(value.trim()).ok();
        }
    }
    decode_sha256(trimmed).ok()
}

/// Outcome of mapping an HTTP status that is neither 200, 206 nor 416.
#[derive(Debug, Clone)]
pub(crate) enum StatusFailure {
    NeedsSource(BrowserError),
    Failed(BrowserError),
}

pub(crate) fn status_failure(status: u16) -> Option<StatusFailure> {
    match status {
        200 | 206 | 416 => None,
        401 | 403 => Some(StatusFailure::NeedsSource(failure(
            ErrorCode::PolicyDenied,
            true,
            "auth-expired",
        ))),
        404 | 410 => Some(StatusFailure::Failed(failure(
            ErrorCode::NotFound,
            false,
            &format!("http-{status}"),
        ))),
        407 => Some(StatusFailure::Failed(failure(
            ErrorCode::ProxyFailed,
            true,
            "proxy-auth",
        ))),
        408 | 425 | 429 => Some(StatusFailure::Failed(failure(
            ErrorCode::Unavailable,
            true,
            &format!("http-{status}"),
        ))),
        500..=599 => Some(StatusFailure::Failed(failure(
            ErrorCode::Unavailable,
            true,
            &format!("http-{status}"),
        ))),
        400..=499 => Some(StatusFailure::Failed(failure(
            ErrorCode::Unavailable,
            false,
            &format!("http-{status}"),
        ))),
        300..=399 => Some(StatusFailure::Failed(failure(
            ErrorCode::InvalidUrl,
            false,
            "redirect",
        ))),
        _ => Some(StatusFailure::Failed(failure(
            ErrorCode::Unavailable,
            false,
            &format!("http-{status}"),
        ))),
    }
}

/// Map a transport error to a stable code. TLS and proxy failures are
/// distinguished from generic direct-connect failures and never leak the URL
/// or native error text.
pub(crate) fn map_transport_error(error: &reqwest::Error, route: &ResolvedEgress) -> BrowserError {
    if error.is_timeout() {
        return failure(ErrorCode::Timeout, true, "timeout");
    }
    if error.is_redirect() {
        return failure(ErrorCode::InvalidUrl, false, "redirect");
    }
    if is_tls_error(error) {
        return failure(ErrorCode::TlsFailed, false, "tls");
    }
    if route.proxy.is_some() {
        if error.is_connect() || error.is_request() || error.is_body() {
            return failure(ErrorCode::ProxyFailed, true, "proxy");
        }
    }
    if error.is_connect() {
        return failure(ErrorCode::Unavailable, true, "connect");
    }
    if error.is_body() || error.is_decode() {
        return failure(ErrorCode::SourceChanged, true, "body");
    }
    if error.is_builder() {
        return failure(ErrorCode::InvalidUrl, false, "request");
    }
    failure(ErrorCode::Unavailable, true, "network")
}

fn is_tls_error(error: &reqwest::Error) -> bool {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    let mut depth = 0;
    while let Some(current) = source {
        depth += 1;
        if depth > 8 {
            break;
        }
        let text = current.to_string().to_ascii_lowercase();
        if text.contains("certificate")
            || text.contains("tls")
            || text.contains("ssl")
            || text.contains("handshake")
            || text.contains("rustls")
        {
            return true;
        }
        let type_name = std::any::type_name_of_val(current).to_ascii_lowercase();
        if type_name.contains("rustls") || type_name.contains("tls") {
            return true;
        }
        source = current.source();
    }
    false
}

pub(crate) fn hex_encode(bytes: &[u8]) -> String {
    hex::encode(bytes)
}

#[cfg(test)]
#[path = "tests/http.rs"]
mod tests;
