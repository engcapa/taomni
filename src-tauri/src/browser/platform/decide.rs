//! Pure navigation, new-window, download-metadata and error-mapping rules.
//!
//! Keeping these decisions free of GTK/WebKit types lets the policy be unit
//! tested on any host and makes the security-relevant edge cases (external
//! protocols, reserved addresses, POST popups, opener-dependent script
//! popups, TLS mapping, downloads) auditable in one place. The Linux adapter
//! translates WebKit signal payloads into these inputs and applies the result
//! to the corresponding `WebKitPolicyDecision` / `Download`.

use crate::browser::model::{BrowserError, BrowserRect, ErrorCode, MAX_ZOOM, MIN_ZOOM};
use crate::browser::policy;
use url::Url;

/// Re-validate a URL the driver is about to load. Only absolute, credential-free
/// HTTP(S) URLs that are not application-internal or reserved local control
/// endpoints are accepted; the returned string is the canonical URL.
pub fn validate_target_url(raw: &str) -> Result<String, BrowserError> {
    let parsed = policy::validate_web_url(raw)?;
    if policy::is_reserved_address(&parsed) {
        return Err(BrowserError::policy_denied("reserved-address"));
    }
    Ok(parsed.to_string())
}

/// Whether a top-level or subframe navigation action may proceed.
///
/// WebKitGTK 2.52 exposes no main-frame flag on `WebKitNavigationAction`
/// (`decide-policy` fires for both main frames and subframes), and the same
/// binding lacks a per-frame getter. The driver therefore blocks unsafe targets
/// in every frame and relies on frame-agnostic rules:
/// - HTTP(S) non-reserved URLs are allowed for all frames.
/// - `about:blank` / `about:srcdoc` are allowed because empty iframes need
///   them; blank documents never produce load/title/uri events.
/// - Every other scheme is blocked. Known internal/script schemes
///   (`file:`, `data:`, `javascript:`, `blob:`, `tauri:`, `taomni-*`, ...)
///   produce a permission-denied notice; unknown custom schemes are reported
///   as external protocols so Core can explain the block.
/// - Reserved addresses (application-internal aliases, cloud metadata,
///   configured QA/dev control ports) are blocked with `POLICY_DENIED`.
///
/// Redirect blocks are reported by WebKit itself through `load-failed`
/// (`WEBKIT_POLICY_ERROR_FRAME_LOAD_INTERRUPTED_BY_POLICY_CHANGE`), so the
/// caller suppresses the extra notice for `is_redirect` actions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavigationVerdict {
    Allow,
    AllowBlank,
    External {
        scheme: String,
    },
    Blocked {
        reason: &'static str,
        kind: &'static str,
    },
}

/// Schemes that are never handed to an external application; they are either
/// script/local-content schemes or browser-internal aliases.
fn is_internal_blocked_scheme(scheme: &str) -> bool {
    matches!(
        scheme,
        "file"
            | "data"
            | "javascript"
            | "blob"
            | "tauri"
            | "taomni-preview"
            | "taomni-plugin"
            | "asset"
            | "ipc"
            | "chrome"
            | "view-source"
            | "filesystem"
            | "ws"
            | "wss"
            | "ftp"
            | "resource"
    )
}

fn is_blank_about(parsed: &Url) -> bool {
    parsed.scheme() == "about" && matches!(parsed.path(), "blank" | "srcdoc")
}

/// Classify a navigation target URL from `decide-policy`.
pub fn classify_navigation_url(raw: &str) -> NavigationVerdict {
    let raw = raw.trim();
    if raw.is_empty() {
        return NavigationVerdict::Blocked {
            reason: "invalid-url",
            kind: "navigation-blocked",
        };
    }
    let Ok(parsed) = Url::parse(raw) else {
        return NavigationVerdict::Blocked {
            reason: "invalid-url",
            kind: "navigation-blocked",
        };
    };
    let scheme = parsed.scheme();
    match scheme {
        "http" | "https" => match policy::validate_web_url(raw) {
            Ok(_) => NavigationVerdict::Allow,
            Err(error) => NavigationVerdict::Blocked {
                reason: match error.detail_id.as_deref() {
                    Some("reserved-address") => "reserved-address",
                    Some("credentials") => "credentials",
                    _ => "invalid-url",
                },
                kind: "navigation-blocked",
            },
        },
        "about" => {
            if is_blank_about(&parsed) {
                NavigationVerdict::AllowBlank
            } else {
                NavigationVerdict::Blocked {
                    reason: "unsupported-scheme",
                    kind: "protocol",
                }
            }
        }
        other if is_internal_blocked_scheme(other) => NavigationVerdict::Blocked {
            reason: "unsupported-scheme",
            kind: "protocol",
        },
        other => NavigationVerdict::External {
            scheme: other.to_string(),
        },
    }
}

/// Preserve scheme and reserved-origin policy before consulting the physical
/// view's explicit development-site scope. No DNS resolution runs here.
pub(crate) fn scoped_navigation(
    raw: &str,
    grant: Option<&taomni_browser_routing::address_space::DevelopmentOrigin>,
    source: Option<&str>,
    original_document_request: bool,
) -> NavigationVerdict {
    let verdict = classify_navigation_url(raw);
    if verdict != NavigationVerdict::Allow {
        return verdict;
    }
    let Ok(url) = Url::parse(raw) else {
        return NavigationVerdict::Blocked {
            kind: "navigation-blocked",
            reason: "invalid-url",
        };
    };
    if taomni_browser_routing::address_space::protected(&url)
        && !grant.is_some_and(|g| g.admits(&url, source, original_document_request))
    {
        return NavigationVerdict::Blocked {
            kind: "local-address-scope",
            reason: "local-address-scope",
        };
    }
    verdict
}

/// Navigation type of a new-window request, collapsed from WebKit's
/// `WebKitNavigationType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowNavType {
    Link,
    Form,
    Other,
}

impl WindowNavType {
    /// Script-initiated windows (`window.open`) report `Other`; link clicks
    /// (`target=_blank` / "Open Link in New Window") report `Link`.
    pub fn is_script_initiated(self) -> bool {
        matches!(self, Self::Other)
    }
}

/// Inputs extracted from the `create` signal's `WebKitNavigationAction`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWindowAction {
    pub uri: String,
    pub method: String,
    pub user_gesture: bool,
    pub is_redirect: bool,
    pub nav_type: WindowNavType,
}

/// Admission result for a new-window request. The driver always returns no
/// widget from `create`; `Request` tells Core to add a tab, everything else is
/// blocked with an explanation (never converted from POST to GET).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewWindowVerdict {
    Request {
        url: String,
        method: String,
        user_gesture: bool,
    },
    External {
        scheme: String,
    },
    Blocked {
        url: String,
        reason: &'static str,
    },
}

/// Admit a new-window request per design §3.2:
/// - only a known GET, with a real user gesture, for a non-reserved HTTP(S)
///   URL; a missing/`UNKNOWN` method is never inferred as GET (`unknown-method`);
/// - `POST`/other methods are blocked as-is (`post` / `non-get`), never
///   downgraded;
/// - script-initiated windows (`window.open`, WebKit `NavigationType::Other`)
///   are blocked with `popup`: a separate tab cannot provide `window.opener` or
///   cross-window POST semantics, and WebKitGTK reports `is_user_gesture=1`
///   even for `setTimeout(() => window.open(...))`, so the navigation type is
///   the only reliable discriminator (verified with WebKitGTK 2.52.6). Core
///   maps this reason to the `popup-blocked` notice that QA expects;
/// - `!is_user_gesture` link/form requests are also blocked as `popup`;
/// - external protocols are reported and blocked; `about:blank` popups,
///   redirects and reserved addresses are blocked.
pub fn classify_new_window(action: &NewWindowAction) -> NewWindowVerdict {
    let raw = action.uri.trim();
    let blocked = |reason: &'static str| NewWindowVerdict::Blocked {
        url: raw.to_string(),
        reason,
    };
    if raw.is_empty() {
        return blocked("invalid-url");
    }
    let Ok(parsed) = Url::parse(raw) else {
        return blocked("invalid-url");
    };
    match parsed.scheme() {
        "http" | "https" => {
            if policy::is_reserved_address(&parsed) {
                return blocked("reserved-address");
            }
        }
        "about" if is_blank_about(&parsed) => return blocked("unsupported-scheme"),
        other if is_internal_blocked_scheme(other) => return blocked("unsupported-scheme"),
        other => {
            return NewWindowVerdict::External {
                scheme: other.to_string(),
            };
        }
    }
    // A user gesture proves only that the user acted; it never proves the
    // request method. An adapter that cannot read the native method must pass
    // an empty/`UNKNOWN` value and is blocked rather than guessed as GET.
    let method = action.method.trim().to_ascii_uppercase();
    if method.is_empty() || method == "UNKNOWN" {
        return blocked("unknown-method");
    }
    if method == "POST" {
        return blocked("post");
    }
    if method != "GET" {
        return blocked("non-get");
    }
    if action.is_redirect {
        return blocked("redirect");
    }
    // WebKitGTK's `is_user_gesture` is not trustworthy for `create` (it
    // reports true even for an ungated `setTimeout(() => window.open(...))`),
    // so script-initiated windows are classified by navigation type. Both
    // cases surface the same `popup` block reason.
    if action.nav_type.is_script_initiated() {
        return blocked("popup");
    }
    if !action.user_gesture {
        return blocked("popup");
    }
    NewWindowVerdict::Request {
        url: parsed.to_string(),
        method,
        user_gesture: true,
    }
}

/// Coarse classification of a WebKit `load-failed` error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadFailureKind {
    Cancelled,
    Tls,
    Timeout,
    Policy,
    UnknownProtocol,
    Proxy,
    Network,
}

/// Map a failed load to a contract error. Routing matters for network errors:
/// when an explicit proxy is active, a transport/DNS failure is reported as
/// `PROXY_FAILED` (Core stops and offers "check proxy"/retry) instead of a
/// generic network error; direct mode reports `UNAVAILABLE`. TLS failures are
/// never downgraded or ignored. Error detail ids never contain URLs or native
/// exception text.
pub fn map_load_failure(kind: LoadFailureKind, route_is_proxy: bool) -> BrowserError {
    match kind {
        LoadFailureKind::Cancelled => {
            BrowserError::new(ErrorCode::Cancelled, true).detail("cancelled")
        }
        LoadFailureKind::Tls => {
            BrowserError::new(ErrorCode::TlsFailed, false).detail("certificate")
        }
        LoadFailureKind::Timeout => {
            BrowserError::new(ErrorCode::Timeout, true).detail("network-timeout")
        }
        LoadFailureKind::Policy => BrowserError::policy_denied("navigation-blocked"),
        LoadFailureKind::UnknownProtocol => BrowserError::policy_denied("protocol"),
        LoadFailureKind::Proxy => {
            BrowserError::new(ErrorCode::ProxyFailed, true).detail("proxy-route")
        }
        LoadFailureKind::Network => {
            if route_is_proxy {
                BrowserError::new(ErrorCode::ProxyFailed, true).detail("proxy-route")
            } else {
                // Connection refused/reset/DNS failures are transient; the error
                // view must offer Retry and re-request the failed target.
                BrowserError::new(ErrorCode::Unavailable, true).detail("network")
            }
        }
    }
}

/// Clamp a zoom request to the supported range. Non-finite input is rejected
/// (the Core projection only ever sends finite numbers).
pub fn clamp_zoom(zoom: f64) -> Result<f64, BrowserError> {
    if !zoom.is_finite() {
        return Err(BrowserError::new(ErrorCode::Unsupported, false).detail("zoom"));
    }
    Ok(zoom.clamp(MIN_ZOOM, MAX_ZOOM))
}

/// Stored window layout (shell CSS/logical pixels, relative to the trusted
/// shell WebView's content area).
#[derive(Debug, Clone, PartialEq)]
pub struct WindowLayout {
    pub rect: BrowserRect,
    pub visible: bool,
}

/// Effective native view rectangle after checking visibility, window mapping
/// and exclusive/zero sizes. `None` means every view in the window must be
/// hidden (minimized, hidden, layout invisible, empty rectangle or invalid
/// numbers). The result is in GTK logical pixels; the adapter adds the shell
/// WebView's offset inside the overlay and clamps to the window.
pub fn effective_layout(
    layout: Option<&WindowLayout>,
    mapped: bool,
    iconified: bool,
) -> Option<(i32, i32, i32, i32)> {
    let layout = layout?;
    if !layout.visible || !mapped || iconified {
        return None;
    }
    let rect = &layout.rect;
    if !rect.is_valid() || rect.is_empty() {
        return None;
    }
    let x = rect.x.round();
    let y = rect.y.round();
    let width = rect.width.round();
    let height = rect.height.round();
    if ![x, y, width, height].iter().all(|value| value.is_finite()) {
        return None;
    }
    if x < 0.0 || y < 0.0 || width < 1.0 || height < 1.0 {
        return None;
    }
    let clamp = |value: f64| value.min(100_000.0) as i32;
    Some((clamp(x), clamp(y), clamp(width), clamp(height)))
}

/// Parse the SHA-256 digest from a `Digest` (RFC 3230), `Repr-Digest` or
/// `Content-Digest` (RFC 9530) response header and return it as 64 lowercase
/// hex characters. Supports the structured-field colon syntax
/// (`sha-256=:BASE64:`) and the classic token syntax (`sha-256=BASE64`).
/// Returns `None` when absent, malformed or not 32 bytes; the driver never
/// computes a digest over a cancelled body.
pub fn parse_digest_sha256(header_value: &str) -> Option<String> {
    use base64::Engine;
    for part in header_value.split(',') {
        let part = part.trim();
        let Some((name, raw)) = part.split_once('=') else {
            continue;
        };
        if !name.trim().eq_ignore_ascii_case("sha-256") {
            continue;
        }
        let mut value = raw.trim();
        if value.len() >= 2 && value.starts_with(':') && value.ends_with(':') {
            value = &value[1..value.len() - 1];
        }
        value = value.trim_matches('"');
        if value.is_empty() {
            return None;
        }
        let engines: [&dyn Fn(&str) -> Result<Vec<u8>, base64::DecodeError>; 4] = [
            &|text| base64::engine::general_purpose::STANDARD.decode(text),
            &|text| base64::engine::general_purpose::STANDARD_NO_PAD.decode(text),
            &|text| base64::engine::general_purpose::URL_SAFE.decode(text),
            &|text| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(text),
        ];
        for decode in engines {
            let Ok(bytes) = decode(value) else {
                continue;
            };
            if bytes.len() == 32 {
                return Some(hex::encode(bytes));
            }
        }
        return None;
    }
    None
}

/// Choose a safe suggested filename for a download offer: prefer the engine's
/// `Content-Disposition` filename, otherwise derive the last URL path segment.
/// Directory components, control characters and device names are stripped by
/// `policy::sanitize_download_filename`; an empty result becomes `download`.
pub fn download_file_name(suggested: Option<&str>, url: &str) -> String {
    if let Some(name) = suggested.map(str::trim).filter(|name| !name.is_empty()) {
        return policy::sanitize_download_filename(name);
    }
    let from_url = Url::parse(url)
        .ok()
        .and_then(|parsed| {
            parsed
                .path_segments()
                .and_then(|mut segments| segments.next_back().map(str::to_string))
        })
        .filter(|segment| !segment.is_empty());
    match from_url {
        Some(name) => policy::sanitize_download_filename(&name),
        None => "download".to_string(),
    }
}

/// Parse an HTTP `Content-Length` value; non-numeric or missing values mean the
/// total size is unknown.
pub fn parse_content_length(raw: Option<&str>) -> Option<u64> {
    raw.map(str::trim)?
        .parse::<u64>()
        .ok()
        .filter(|value| *value > 0)
}

#[cfg(test)]
#[path = "decide_tests.rs"]
mod tests;
