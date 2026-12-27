//! Pure native-download interception classification (R08).
//!
//! The driver gathers only plain facts at `download-started` (never header or
//! cookie values) and asks this module how a native download may be fulfilled:
//!
//! - [`InterceptionDecision::ManagedGet`]: the request was proven to be an
//!   anonymous, replay-safe public `GET` whose response did not redirect and
//!   is not an auth/login page. Core may cancel the engine and replay it with
//!   the independent client, then enforce the recorded identity evidence.
//!   Missing request method, final URL, status or MIME evidence never reaches
//!   `ManagedGet`: those observations stay engine-owned (or are rejected when
//!   the adapter cannot capture the single native response).
//! - [`InterceptionDecision::EngineManaged`]: identity depends on the native
//!   engine (site cookies/auth, redirects, one-time URLs, `Set-Cookie`, non-GET
//!   or unknown methods, partial responses). The engine keeps its single
//!   request and captures the body into the private temp file; Core must never
//!   re-issue it.
//! - [`InterceptionDecision::Reject`]: never create an offer/task. Auth
//!   failures (`401`/`403`), non-2xx responses and redirects to login/HTML
//!   pages are reported with a notice and the old artifact is untouched.
//! - [`InterceptionDecision::ProbeCookies`]: every fact looks like an anonymous
//!   public `GET`, but WebKitGTK may add cookies outside the exposed request
//!   headers, so the caller must consult the profile `CookieManager` and
//!   classify again with `site_has_cookies` known.
//!
//! Heuristics are deliberately conservative: a false `EngineManaged` still
//! saves the exact native response (one request, no replay) while a false
//! `ManagedGet` could drop site identity, so anonymous replay is only chosen
//! when no credential/redirect/one-time signal exists and the cookie jar has
//! no cookie for the target URL.

use super::http;
use crate::browser::policy;
use url::Url;

/// Plain observations from `download-started`. No cookie, header value or
/// body content is retained here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InterceptionFacts {
    /// Exact native request method; `None` when WebKitGTK did not expose it.
    pub method: Option<String>,
    /// Requested HTTP(S) URL (validated non-reserved, no userinfo).
    pub request_url: String,
    /// Final response URI after native redirects (`None` when unavailable).
    pub final_url: Option<String>,
    /// Native response status code (`None` when unavailable).
    pub status: Option<u16>,
    /// Response `Content-Type` header or MIME type.
    pub content_type: Option<String>,
    /// Request exposed `Cookie` / `Authorization` / `Proxy-Authorization`.
    pub request_has_credentials: bool,
    /// Response carried a `Set-Cookie` header.
    pub response_sets_cookie: bool,
    /// Response carried a `Content-Disposition` header.
    pub has_content_disposition: bool,
}

/// Response metadata forwarded to Core after classification (never header
/// values except allowlisted validators/digest). Missing values stay `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DownloadMetadata {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub digest_sha256: Option<String>,
    pub size: Option<u64>,
}

/// Normalized facts carried by one `DownloadRequested` event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadEventFacts {
    /// Observed native method, or `UNKNOWN` when the adapter could not read it.
    pub method: String,
    pub url: String,
    pub final_url: Option<String>,
    pub status: Option<u16>,
    pub mime: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub digest_sha256: Option<String>,
    pub size: Option<u64>,
}

/// Adapter-independent outcome of classifying one native download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadPlan {
    /// Confirmed anonymous public GET: Core may cancel the engine and replay.
    ManagedGet(DownloadEventFacts),
    /// The engine owns the single native response; Core must not re-issue it.
    EngineManaged {
        reason: &'static str,
        facts: DownloadEventFacts,
    },
    /// Unsafe response or no native capture available: create no offer/task.
    Reject { reason: &'static str },
}

/// Classification outcome for one native download interception.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InterceptionDecision {
    ManagedGet,
    EngineManaged { reason: &'static str },
    Reject { reason: &'static str },
    ProbeCookies,
}

fn reject(reason: &'static str) -> InterceptionDecision {
    InterceptionDecision::Reject { reason }
}

fn engine(reason: &'static str) -> InterceptionDecision {
    InterceptionDecision::EngineManaged { reason }
}

/// Canonical HTTP(S) URL key used for redirect/final-URL comparisons: parsed
/// and normalized, fragment removed. `None` for invalid, reserved or
/// credential-bearing URLs.
pub fn normalized_url_key(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let mut parsed = policy::validate_web_url(raw).ok()?;
    if policy::is_reserved_address(&parsed) {
        return None;
    }
    parsed.set_fragment(None);
    Some(parsed.to_string())
}

/// Cookie scope needed to decide whether a stored cookie could be attached to
/// a native request. Values are compared locally and never logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CookieScope {
    pub domain: String,
    pub path: String,
    pub secure: bool,
}

/// Whether a stored cookie may apply to `raw_url`. Conservative: a cookie for
/// a matching domain/path (or any secure-cookie match) counts as site identity
/// even if it would not actually be sent, so identity-dependent requests stay
/// engine-owned.
pub fn cookie_applies_to_url(scope: &CookieScope, raw_url: &str) -> bool {
    let Ok(url) = Url::parse(raw_url.trim()) else {
        return true;
    };
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    if host.is_empty() {
        return true;
    }
    let domain = scope
        .domain
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    if domain.is_empty() {
        return true;
    }
    let host_matches = host == domain || host.ends_with(&format!(".{domain}"));
    if !host_matches {
        return false;
    }
    if scope.secure && url.scheme() != "https" {
        return false;
    }
    let cookie_path = scope.path.trim();
    let cookie_path = if cookie_path.is_empty() {
        "/"
    } else {
        cookie_path
    };
    let request_path = url.path();
    request_path == cookie_path
        || (request_path.starts_with(cookie_path)
            && (cookie_path.ends_with('/')
                || request_path.as_bytes().get(cookie_path.len()) == Some(&b'/')))
}

/// Whether `raw` carries one-time / signed-URL / auth indicators in userinfo
/// or query parameter names. Values are never inspected or retained.
pub fn one_time_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw.trim()) else {
        return false;
    };
    if !url.username().is_empty() || url.password().is_some() {
        return true;
    }
    const SENSITIVE: [&str; 36] = [
        "token",
        "access_token",
        "id_token",
        "auth",
        "authorization",
        "signature",
        "sig",
        "expires",
        "expiry",
        "expire",
        "x-amz-signature",
        "x-amz-credential",
        "x-amz-expires",
        "x-amz-security-token",
        "x-goog-signature",
        "x-goog-credential",
        "x-goog-expires",
        "googleaccessid",
        "key",
        "api_key",
        "apikey",
        "key-pair-id",
        "policy",
        "session",
        "sessionid",
        "sid",
        "ticket",
        "otp",
        "nonce",
        "code",
        "download_token",
        "sas",
        "se",
        "sp",
        "sv",
        "sr",
    ];
    url.query_pairs().any(|(name, _)| {
        let name = name.trim().to_ascii_lowercase();
        SENSITIVE.contains(&name.as_str())
    })
}

/// Whether a URL looks like a login / auth / session endpoint (path segments,
/// login-like host prefix, or an auth-return query parameter).
pub fn login_like_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw.trim()) else {
        return false;
    };
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    const HOST_PREFIXES: [&str; 7] = [
        "login.",
        "signin.",
        "auth.",
        "sso.",
        "accounts.",
        "account.",
        "id.",
    ];
    if HOST_PREFIXES.iter().any(|prefix| host.starts_with(prefix)) {
        return true;
    }
    let path = url.path().to_ascii_lowercase();
    const SEGMENTS: [&str; 15] = [
        "login",
        "signin",
        "sign-in",
        "sign_in",
        "logout",
        "auth",
        "authorize",
        "oauth",
        "oauth2",
        "sso",
        "session",
        "sessions",
        "accounts",
        "account",
        "wp-login.php",
    ];
    if path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .any(|segment| SEGMENTS.contains(&segment))
    {
        return true;
    }
    let full = path.trim_matches('/');
    if full.contains("login") || full.contains("signin") || full.contains("sign-in") {
        return true;
    }
    url.query_pairs().any(|(name, _)| {
        let name = name.trim().to_ascii_lowercase();
        matches!(
            name.as_str(),
            "next"
                | "return"
                | "returnurl"
                | "return_url"
                | "redirect"
                | "redirect_uri"
                | "continue"
        )
    })
}

/// Whether a request URL looks like a file/export/download endpoint (path
/// keyword or non-document file extension). `<a download>` HTML pages such as
/// `/report.html` are intentionally not matched so user-intended HTML
/// downloads are not rejected as login pages.
pub fn download_like_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw.trim()) else {
        return false;
    };
    let path = url.path().to_ascii_lowercase();
    let segments: Vec<&str> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    const KEYWORDS: [&str; 16] = [
        "download",
        "downloads",
        "export",
        "exports",
        "attachment",
        "attachments",
        "file",
        "files",
        "getfile",
        "get-file",
        "fetch",
        "raw",
        "media",
        "content",
        "get",
        "save",
    ];
    if segments.iter().any(|segment| {
        KEYWORDS.contains(segment)
            || segment.contains("download")
            || segment.contains("export")
            || segment.contains("attachment")
    }) {
        return true;
    }
    let last = segments.last().copied().unwrap_or("");
    let extension = last.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    const BINARY_EXTENSIONS: [&str; 31] = [
        "bin", "zip", "tar", "gz", "tgz", "bz2", "xz", "7z", "rar", "pdf", "csv", "xlsx", "xls",
        "docx", "doc", "pptx", "ppt", "json", "xml", "mp4", "mp3", "avi", "mov", "png", "jpg",
        "jpeg", "gif", "webp", "svg", "apk", "iso",
    ];
    BINARY_EXTENSIONS.contains(&extension)
}

fn is_html(content_type: Option<&str>) -> bool {
    content_type.is_some_and(|value| {
        http::same_content_type(value, "text/html")
            || http::same_content_type(value, "application/xhtml+xml")
    })
}

/// Classify one interception. `site_has_cookies` is the CookieManager probe
/// result for `request_url` (`None` = not probed yet).
pub fn classify_interception(
    facts: &InterceptionFacts,
    site_has_cookies: Option<bool>,
) -> InterceptionDecision {
    let Some(request_key) = normalized_url_key(&facts.request_url) else {
        return reject("unsupported-response");
    };
    let final_key = match facts
        .final_url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(raw) => match normalized_url_key(raw) {
            Some(key) => Some(key),
            None => return reject("unsupported-response"),
        },
        None => None,
    };
    // A missing final response URI means redirect/login evidence is unknown;
    // the request may never be treated as a replay-safe public GET.
    let final_missing = final_key.is_none();
    let redirected = final_key
        .as_deref()
        .is_some_and(|resolved| resolved != request_key.as_str());

    // Auth failures and error statuses are never offered as a file.
    match facts.status {
        Some(401) | Some(403) => return reject("auth-required"),
        Some(status) if !(200..=299).contains(&status) => return reject("unsupported-response"),
        _ => {}
    }

    let content_type = facts
        .content_type
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let html = is_html(content_type);
    let final_for_login = final_key.as_deref().unwrap_or(request_key.as_str());
    let login_final = login_like_url(final_for_login);
    let download_like = download_like_url(&facts.request_url);

    // A redirect that lands on an HTML login page (or on a generic HTML page
    // for a file-like download endpoint, or without attachment intent) is an
    // auth page, not the requested artifact.
    if redirected && html {
        if login_final || download_like || !facts.has_content_disposition {
            return reject("login-page");
        }
    }

    let method = facts
        .method
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let is_get = method.is_some_and(|value| value.eq_ignore_ascii_case("GET"));

    // Only a plain 200 can be an anonymous replay-safe representation. A 206
    // (or other 2xx) is captured by the engine as-is.
    if facts.status == Some(206) {
        return engine("partial-response");
    }
    if facts.status.is_some_and(|status| status != 200) {
        return engine("non-200-response");
    }

    let has_site_identity = facts.request_has_credentials || site_has_cookies == Some(true);

    // A same-URL 200 HTML page without attachment intent while site identity is
    // in use on a file-like endpoint is a login/notice page, not a download.
    if !redirected && html && has_site_identity && !facts.has_content_disposition && download_like {
        return reject("login-page");
    }

    if !is_get {
        return engine(if method.is_some() {
            "non-get"
        } else {
            "unknown-method"
        });
    }
    if final_missing {
        return engine("unknown-final-url");
    }
    if facts.status.is_none() {
        return engine("unknown-status");
    }
    if content_type.is_none() {
        return engine("unknown-content-type");
    }
    if facts.request_has_credentials {
        return engine("request-credentials");
    }
    if facts.response_sets_cookie {
        return engine("set-cookie");
    }
    if one_time_url(&facts.request_url) || facts.final_url.as_deref().is_some_and(one_time_url) {
        return engine("one-time-url");
    }
    if redirected {
        return engine("redirect");
    }
    if html && has_site_identity {
        return engine("site-cookies");
    }
    match site_has_cookies {
        None => InterceptionDecision::ProbeCookies,
        Some(true) => engine("site-cookies"),
        Some(false) => InterceptionDecision::ManagedGet,
    }
}

/// Native original/final URL equality is not evidence that every hop in
/// between was observed. Even an otherwise anonymous GET stays engine-owned
/// unless the complete redirect history is positively verified.
pub(crate) fn classify_with_chain_evidence(
    facts: &InterceptionFacts,
    site_has_cookies: Option<bool>,
    chain_verified: bool,
) -> InterceptionDecision {
    let decision = classify_interception(facts, site_has_cookies);
    if chain_verified {
        return decision;
    }
    // Missing cookie evidence may hide a file-like HTML login response.
    // Preserve the conservative rejection without claiming cookies existed.
    if site_has_cookies.is_none()
        && let InterceptionDecision::Reject { reason } = classify_interception(facts, Some(true))
    {
        return reject(reason);
    }
    if is_html(facts.content_type.as_deref())
        && !facts.has_content_disposition
        && login_like_url(facts.final_url.as_deref().unwrap_or(&facts.request_url))
    {
        return reject("login-page");
    }
    match decision {
        InterceptionDecision::ManagedGet | InterceptionDecision::ProbeCookies => {
            engine("redirect-chain-unknown")
        }
        other => other,
    }
}

/// Turn one classification into a platform-independent download plan.
///
/// `can_capture_engine` is true only when the adapter can keep the native
/// request and write its single response to the private engine temp file.
/// When it is false, non-replayable or unproven observations are rejected
/// instead of being silently promoted to an anonymous `ManagedGet`.
pub fn plan_interception(
    facts: &InterceptionFacts,
    site_has_cookies: Option<bool>,
    metadata: &DownloadMetadata,
    can_capture_engine: bool,
) -> DownloadPlan {
    build_plan(
        facts,
        metadata,
        can_capture_engine,
        classify_interception(facts, site_has_cookies),
    )
}

/// Production native adapters must explicitly establish complete redirect
/// history before the generic replay-safe classification is usable.
pub(crate) fn plan_with_chain_evidence(
    facts: &InterceptionFacts,
    site_has_cookies: Option<bool>,
    metadata: &DownloadMetadata,
    can_capture_engine: bool,
    chain_verified: bool,
) -> DownloadPlan {
    build_plan(
        facts,
        metadata,
        can_capture_engine,
        classify_with_chain_evidence(facts, site_has_cookies, chain_verified),
    )
}

fn build_plan(
    facts: &InterceptionFacts,
    metadata: &DownloadMetadata,
    can_capture_engine: bool,
    decision: InterceptionDecision,
) -> DownloadPlan {
    let event_facts = |method: String| DownloadEventFacts {
        method,
        url: facts.request_url.trim().to_string(),
        final_url: facts
            .final_url
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned),
        status: facts.status,
        mime: facts
            .content_type
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned),
        etag: metadata.etag.clone(),
        last_modified: metadata.last_modified.clone(),
        digest_sha256: metadata.digest_sha256.clone(),
        size: metadata.size,
    };
    let observed_method = facts
        .method
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| value.to_ascii_uppercase())
        .unwrap_or_else(|| "UNKNOWN".to_string());
    match decision {
        InterceptionDecision::ManagedGet => DownloadPlan::ManagedGet(event_facts("GET".into())),
        InterceptionDecision::EngineManaged { reason } => {
            if can_capture_engine {
                DownloadPlan::EngineManaged {
                    reason,
                    facts: event_facts(observed_method),
                }
            } else {
                DownloadPlan::Reject {
                    reason: "engine-unavailable",
                }
            }
        }
        InterceptionDecision::Reject { reason } => DownloadPlan::Reject { reason },
        InterceptionDecision::ProbeCookies => {
            if can_capture_engine {
                DownloadPlan::EngineManaged {
                    reason: "site-identity-unknown",
                    facts: event_facts(observed_method),
                }
            } else {
                DownloadPlan::Reject {
                    reason: "site-identity-unknown",
                }
            }
        }
    }
}
