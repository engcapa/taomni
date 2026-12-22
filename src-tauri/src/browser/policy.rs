//! URL, search and local-file policy for the built-in browser.
//!
//! The renderer classifies address-bar input with the same rules (see
//! `src/lib/browser/url.ts`). Core re-validates every submitted absolute URL,
//! search template, bookmark and link; it never trusts renderer classification
//! and never turns an invalid URL into a search query.

use super::model::{BrowserError, DEFAULT_SEARCH_TEMPLATE, ErrorCode};
use url::Url;

pub const MAX_URL_LENGTH: usize = 16_384;
pub const MAX_SEARCH_TEMPLATE_LENGTH: usize = 2_048;
pub const MAX_QUERY_LENGTH: usize = 2_048;

/// Decision for one address-bar submission. Mirrors the TS union so both sides
/// can be tested against the same scenarios in design §3.1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddressDecision {
    Navigate { url: String },
    Search { url: String, query: String },
    Error { reason: &'static str },
}

/// Validate a top-level or link HTTP(S) URL. Credentials, control characters,
/// non-HTTP(S) schemes, app-private origins and reserved local control
/// endpoints are rejected; ordinary localhost development sites remain usable.
pub fn validate_web_url(raw: &str) -> Result<Url, BrowserError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(BrowserError::invalid_url("empty"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(BrowserError::invalid_url("control"));
    }
    if trimmed.len() > MAX_URL_LENGTH {
        return Err(BrowserError::invalid_url("too-long"));
    }
    let parsed = Url::parse(trimmed).map_err(|_| BrowserError::invalid_url("invalid"))?;
    validate_parsed_url(&parsed)?;
    Ok(parsed)
}

/// Trusted native link hints must not copy a page-provided title, path, query
/// or fragment into the shell. The source URL is not itself a navigation grant.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn hover_origin(raw: &str) -> Option<String> {
    validate_web_url(raw)
        .ok()
        .map(|u| u.origin().ascii_serialization())
}

fn validate_parsed_url(parsed: &Url) -> Result<(), BrowserError> {
    match parsed.scheme() {
        "http" | "https" => {}
        _ => return Err(BrowserError::invalid_url("unsupported-scheme")),
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(BrowserError::invalid_url("credentials"));
    }
    let Some(host) = parsed.host_str() else {
        return Err(BrowserError::invalid_url("missing-host"));
    };
    if host.is_empty() {
        return Err(BrowserError::invalid_url("missing-host"));
    }
    if is_reserved_address(parsed) {
        return Err(BrowserError::policy_denied("reserved-address"));
    }
    Ok(())
}

/// True for application-internal origins and local control endpoints that a
/// web page must never reach: Tauri IPC/asset/plugin/preview aliases, cloud
/// metadata and running QA/dev control ports.
pub fn is_reserved_address(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return true;
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let space = taomni_browser_routing::address_space::target(url);
    if space == taomni_browser_routing::address_space::Space::Invalid
        || url.host().is_some_and(|h| match h {
            url::Host::Ipv4(ip) => ip.octets() == [169, 254, 169, 254],
            url::Host::Ipv6(ip) => ip
                .to_ipv4_mapped()
                .is_some_and(|v| v.octets() == [169, 254, 169, 254]),
            _ => false,
        })
        || host == "metadata.google.internal"
    {
        return true;
    }
    let reserved_hosts = [
        "tauri.localhost",
        "ipc.localhost",
        "asset.localhost",
        "taomni.localhost",
        "taomni-plugin.localhost",
        "taomni-preview.localhost",
        "wry.localhost",
        "plugin.localhost",
    ];
    if reserved_hosts.iter().any(|reserved| host == *reserved) {
        return true;
    }
    if host.ends_with(".taomni.localhost") || host.ends_with(".tauri.localhost") {
        return true;
    }
    let loopback = space == taomni_browser_routing::address_space::Space::Loopback;
    if loopback {
        if let Some(port) = url.port_or_known_default() {
            if reserved_loopback_ports().contains(&port) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod local_address_tests {
    #[test]
    fn hover_shows_only_the_canonical_host_and_never_a_private_target_or_credential() {
        let origin = super::hover_origin;
        assert_eq!(
            origin("https://EXAMPLE.TEST:8443/private-name?q=hidden#item").as_deref(),
            Some("https://example.test:8443")
        );
        assert_eq!(
            origin("https://example.test:443/path").as_deref(),
            Some("https://example.test")
        );
        for value in [
            "https://user@example.test/",
            "tauri://localhost/home",
            "https://tauri.localhost/",
            "mailto:person@example.test",
            "invalid",
        ] {
            assert!(origin(value).is_none());
        }
    }
    #[test]
    fn reserved_services_stay_closed_even_on_alternative_literal_and_development_hostnames() {
        for raw in [
            "http://work.localhost:1980/",
            "http://[::ffff:127.0.0.1]:1980/",
            "http://[::ffff:169.254.169.254]/",
            "http://0.0.0.0/",
        ] {
            assert!(super::validate_web_url(raw).is_err(), "{raw}");
        }
        for raw in [
            "http://work.localhost:7131/",
            "http://127.example.org:1980/",
        ] {
            assert!(super::validate_web_url(raw).is_ok(), "{raw}");
        }
    }
}

fn reserved_loopback_ports() -> Vec<u16> {
    // The Tauri dev URL default plus QA WebDriver/control ports and any
    // explicitly configured reserved local ports.
    let mut ports = vec![1980u16];
    for key in [
        "TAOMNI_QA_WEBDRIVER_PORT",
        "TAOMNI_QA_RESERVED_PORTS",
        "TAOMNI_DEV_URL",
        "TAOMNI_DEV_SERVER_PORT",
    ] {
        let Ok(value) = std::env::var(key) else {
            continue;
        };
        if key == "TAOMNI_DEV_URL" {
            if let Ok(url) = Url::parse(&value) {
                if let Some(port) = url.port() {
                    ports.push(port);
                }
            }
            continue;
        }
        for part in value.split(',') {
            if let Ok(port) = part.trim().parse::<u16>() {
                if port != 0 {
                    ports.push(port);
                }
            }
        }
    }
    ports
}

fn known_disallowed_scheme(prefix: &str) -> bool {
    matches!(
        prefix,
        "javascript"
            | "data"
            | "file"
            | "blob"
            | "tauri"
            | "about"
            | "chrome"
            | "view-source"
            | "mailto"
            | "tel"
            | "sms"
            | "ftp"
            | "ws"
            | "wss"
            | "taomni-preview"
            | "taomni-plugin"
            | "asset"
            | "ipc"
    )
}

fn looks_like_host_port(input: &str) -> bool {
    // `host:port[/path]` or `[ipv6]:port[/path]`, numeric port only. This keeps
    // `example.org:8080` and `[::1]:3000` from being mistaken for URL schemes.
    let (host, rest) = if let Some(stripped) = input.strip_prefix('[') {
        let Some(end) = stripped.find(']') else {
            return false;
        };
        let host = &stripped[..end];
        let after = &stripped[end + 1..];
        let Some(after) = after.strip_prefix(':') else {
            return false;
        };
        (host, after)
    } else {
        let Some((host, rest)) = input.split_once(':') else {
            return false;
        };
        (host, rest)
    };
    if host.is_empty() {
        return false;
    }
    let port_len = rest.chars().take_while(|ch| ch.is_ascii_digit()).count();
    if port_len == 0 || port_len > 5 {
        return false;
    }
    let port = &rest[..port_len];
    if port.parse::<u16>().map(|value| value == 0).unwrap_or(true) {
        return false;
    }
    let tail = &rest[port_len..];
    (tail.is_empty() || tail.starts_with('/') || tail.starts_with('?') || tail.starts_with('#'))
        && !known_disallowed_scheme(&host.to_ascii_lowercase())
}

fn is_loopback_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == "localhost"
        || host == "127.0.0.1"
        || host == "::1"
        || host == "[::1]"
        || host.starts_with("127.")
}

fn has_whitespace(input: &str) -> bool {
    input.chars().any(char::is_whitespace)
}

fn host_from_candidate(input: &str) -> Option<String> {
    // Only inspect the authority part; path/query may contain anything.
    let authority = input.split(['/', '?', '#']).next().unwrap_or(input).trim();
    if authority.is_empty() {
        return None;
    }
    let host_part = if let Some(stripped) = authority.strip_prefix('[') {
        let end = stripped.find(']')?;
        stripped[..end].to_string()
    } else {
        let before_port = match authority.rsplit_once(':') {
            Some((host, port))
                if !port.is_empty() && port.chars().all(|ch| ch.is_ascii_digit()) =>
            {
                host
            }
            Some(_) => return None,
            None => authority,
        };
        before_port.to_string()
    };
    if host_part.is_empty() {
        return None;
    }
    Some(host_part)
}

fn static_reason(detail: Option<&str>, fallback: &'static str) -> &'static str {
    match detail {
        Some("empty") => "empty",
        Some("control") => "control",
        Some("too-long") => "too-long",
        Some("file-path") => "file-path",
        Some("unsupported-scheme") => "unsupported-scheme",
        Some("credentials") => "credentials",
        Some("missing-host") => "missing-host",
        Some("reserved-address") => "reserved-address",
        Some("invalid") => "invalid",
        Some("search-template") => "search-template",
        _ => fallback,
    }
}

/// Classify address-bar input per design §3.1:
/// - explicit HTTP(S) URL, or host-like input (domain/IP/localhost/port) -> Navigate
/// - plain text/words/Chinese phrases -> Search
/// - explicit invalid URL, file path, credentials, controls -> Error (never search)
pub fn classify_address_input(raw: &str, search_template: &str) -> AddressDecision {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return AddressDecision::Error { reason: "empty" };
    }
    if trimmed.chars().any(char::is_control) {
        return AddressDecision::Error { reason: "control" };
    }
    if trimmed.len() > MAX_URL_LENGTH {
        return AddressDecision::Error { reason: "too-long" };
    }
    // File paths are never searches or web navigations.
    if trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || trimmed.starts_with("./")
        || trimmed.starts_with("../")
        || trimmed.starts_with("~/")
        || trimmed.starts_with(r"\\")
        || is_windows_drive_path(trimmed)
    {
        return AddressDecision::Error {
            reason: "file-path",
        };
    }
    // Explicit scheme (including unknown and disallowed schemes).
    let explicit_scheme = explicit_scheme_of(trimmed);
    if let Some(scheme) = explicit_scheme {
        if scheme == "http" || scheme == "https" {
            return match validate_web_url(trimmed) {
                Ok(url) => AddressDecision::Navigate {
                    url: url.to_string(),
                },
                Err(error) => AddressDecision::Error {
                    reason: static_reason(error.detail_id.as_deref(), "invalid"),
                },
            };
        }
        if known_disallowed_scheme(scheme)
            || trimmed[scheme.len()..].starts_with("://")
            || !looks_like_host_port(trimmed)
        {
            return AddressDecision::Error {
                reason: "unsupported-scheme",
            };
        }
    }
    if has_whitespace(trimmed) {
        return build_search_decision(search_template, trimmed);
    }
    // Host-like candidates: domain, IP, localhost, or host:port.
    let host_candidate = host_from_candidate(trimmed);
    let Some(host) = host_candidate else {
        return AddressDecision::Error { reason: "invalid" };
    };
    let host_lower = host.to_ascii_lowercase();
    let host_has_dot = host_lower.contains('.');
    let host_is_local = is_loopback_host(&host);
    let single_label_with_port = !host_has_dot && !host_is_local && looks_like_host_port(trimmed);
    if !host_has_dot && !host_is_local && !single_label_with_port {
        return build_search_decision(search_template, trimmed);
    }
    // Reject credential-looking inputs (user:pass@host) without sending them to search.
    let authority = trimmed.split(['/', '?', '#']).next().unwrap_or(trimmed);
    if authority.contains('@') {
        return AddressDecision::Error {
            reason: "credentials",
        };
    }
    let scheme = if host_is_local { "http" } else { "https" };
    let candidate = format!("{scheme}://{trimmed}");
    match validate_web_url(&candidate) {
        Ok(url) => AddressDecision::Navigate {
            url: url.to_string(),
        },
        Err(error) => AddressDecision::Error {
            reason: static_reason(error.detail_id.as_deref(), "invalid"),
        },
    }
}

fn is_windows_drive_path(input: &str) -> bool {
    let bytes = input.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

fn explicit_scheme_of(input: &str) -> Option<&str> {
    let bytes = input.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_alphabetic() {
        return None;
    }
    let mut index = 1;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.') {
            index += 1;
            continue;
        }
        if byte == b':' {
            return Some(&input[..index]);
        }
        return None;
    }
    None
}

fn build_search_decision(template: &str, query: &str) -> AddressDecision {
    match build_search_url(template, query) {
        Ok(url) => AddressDecision::Search {
            url: url.to_string(),
            query: query.to_string(),
        },
        Err(error) => AddressDecision::Error {
            reason: static_reason(error.detail_id.as_deref(), "search-template"),
        },
    }
}

/// Validate a custom search template: HTTPS, no credentials/fragment/controls,
/// one query parameter whose value is exactly `{query}`.
pub fn validate_search_template(template: &str) -> Result<Url, BrowserError> {
    let trimmed = template.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_SEARCH_TEMPLATE_LENGTH {
        return Err(BrowserError::invalid_url("search-template"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(BrowserError::invalid_url("search-template"));
    }
    if trimmed.contains('{') ^ trimmed.contains('}') || trimmed.matches("{query}").count() != 1 {
        return Err(BrowserError::invalid_url("search-template"));
    }
    if trimmed.matches('{').count() != 1 || trimmed.matches('}').count() != 1 {
        return Err(BrowserError::invalid_url("search-template"));
    }
    let parsed = Url::parse(trimmed).map_err(|_| BrowserError::invalid_url("search-template"))?;
    if parsed.scheme() != "https" {
        return Err(BrowserError::invalid_url("search-template"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(BrowserError::invalid_url("search-template"));
    }
    if parsed.fragment().is_some() {
        return Err(BrowserError::invalid_url("search-template"));
    }
    let Some(query) = parsed.query() else {
        return Err(BrowserError::invalid_url("search-template"));
    };
    let mut placeholders = 0usize;
    let mut found = false;
    for segment in query.split('&') {
        let value = segment
            .split_once('=')
            .map(|(_, value)| value)
            .unwrap_or("");
        if value == "{query}" {
            found = true;
        }
        placeholders += value.matches("{query}").count();
    }
    if !found || placeholders != 1 {
        return Err(BrowserError::invalid_url("search-template"));
    }
    if is_reserved_address(&parsed) {
        return Err(BrowserError::policy_denied("reserved-address"));
    }
    Ok(parsed)
}

/// Encode the query exactly once and substitute the single `{query}` slot.
pub fn build_search_url(template: &str, query: &str) -> Result<Url, BrowserError> {
    if query.chars().any(char::is_control) {
        return Err(BrowserError::invalid_url("control"));
    }
    if query.trim().is_empty() {
        return Err(BrowserError::invalid_url("empty"));
    }
    if query.len() > MAX_QUERY_LENGTH {
        return Err(BrowserError::invalid_url("too-long"));
    }
    validate_search_template(template)?;
    let encoded = urlencoding::encode(query);
    let filled = template.replacen("{query}", &encoded, 1);
    validate_web_url(&filled).map_err(|error| {
        // A valid template can only fail here for reserved/invalid targets.
        if error.code == ErrorCode::PolicyDenied {
            error
        } else {
            BrowserError::invalid_url("search-template")
        }
    })
}

pub fn known_search_engine(template: &str) -> &'static str {
    match template {
        DEFAULT_SEARCH_TEMPLATE => "bing",
        crate::browser::model::GOOGLE_SEARCH_TEMPLATE => "google",
        crate::browser::model::DUCKDUCKGO_SEARCH_TEMPLATE => "duckduckgo",
        _ => "custom",
    }
}

/// Normalized key used for bookmark de-duplication and history storage:
/// canonical scheme/host, default port omitted, fragment removed.
pub fn normalize_url_key(raw: &str) -> Result<String, BrowserError> {
    let mut parsed = validate_web_url(raw)?;
    parsed.set_fragment(None);
    Ok(parsed.to_string())
}

pub fn display_host(raw: &str) -> Option<String> {
    Url::parse(raw)
        .ok()
        .and_then(|parsed| parsed.host_str().map(|host| host.to_ascii_lowercase()))
}

mod filenames;
pub use filenames::sanitize_download_filename;
pub(crate) use filenames::{download_risk, safe_selected_filename};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::model::{DUCKDUCKGO_SEARCH_TEMPLATE, GOOGLE_SEARCH_TEMPLATE};

    #[test]
    fn explicit_addresses_and_host_candidates_navigate() {
        let cases = [
            ("https://example.org/a?q=1", "https://example.org/a?q=1"),
            ("http://intranet:8080", "http://intranet:8080/"),
            ("example.org/docs", "https://example.org/docs"),
            ("localhost:3000/app", "http://localhost:3000/app"),
            ("127.0.0.1:8080", "http://127.0.0.1:8080/"),
            ("[::1]:9000/x", "http://[::1]:9000/x"),
            ("192.168.1.10:8080", "https://192.168.1.10:8080/"),
            ("intranet:8443", "https://intranet:8443/"),
        ];
        for (input, expected) in cases {
            match classify_address_input(input, DEFAULT_SEARCH_TEMPLATE) {
                AddressDecision::Navigate { url } => assert_eq!(url, expected, "input {input}"),
                other => panic!("expected navigate for {input}, got {other:?}"),
            }
        }
    }

    #[test]
    fn plain_text_and_chinese_phrases_search_only_on_submit() {
        for input in ["git 合并分支", "example", "rust lang", "中文 + & 100%"] {
            match classify_address_input(input, DEFAULT_SEARCH_TEMPLATE) {
                AddressDecision::Search { url, query } => {
                    assert_eq!(query, input);
                    assert!(url.starts_with("https://www.bing.com/search?q="));
                }
                other => panic!("expected search for {input}, got {other:?}"),
            }
        }
        let AddressDecision::Search { url, .. } =
            classify_address_input("中文 + & 100%", DEFAULT_SEARCH_TEMPLATE)
        else {
            panic!("expected search");
        };
        // Percent used in the query is encoded once, not double-encoded.
        assert!(url.contains("100%25"), "query not encoded once: {url}");
        assert!(!url.contains("%2525"), "query double-encoded: {url}");
        assert!(url.contains("%E4%B8%AD%E6%96%87"));
    }

    #[test]
    fn invalid_explicit_inputs_error_and_never_search() {
        let cases = [
            ("", "empty"),
            ("  ", "empty"),
            ("javascript:alert(1)", "unsupported-scheme"),
            ("data:text/html,<b>x</b>", "unsupported-scheme"),
            ("file:///etc/passwd", "unsupported-scheme"),
            ("blob:https://example.org/id", "unsupported-scheme"),
            ("tauri://localhost/index.html", "unsupported-scheme"),
            ("foo://example.org", "unsupported-scheme"),
            ("https://user:pass@example.org/", "credentials"),
            ("example.org/path\nnext", "control"),
            ("/etc/passwd", "file-path"),
            ("./relative.html", "file-path"),
            ("../parent", "file-path"),
            ("C:\\Windows\\system32", "file-path"),
            ("\\\\server\\share", "file-path"),
            ("http://tauri.localhost/", "reserved-address"),
            ("https://ipc.localhost/", "reserved-address"),
            ("http://localhost:1980/", "reserved-address"),
            (
                "https://169.254.169.254/latest/meta-data/",
                "reserved-address",
            ),
        ];
        for (input, reason) in cases {
            assert_eq!(
                classify_address_input(input, DEFAULT_SEARCH_TEMPLATE),
                AddressDecision::Error { reason },
                "input {input:?}"
            );
        }
    }

    #[test]
    fn validation_rejects_credentials_and_non_http_schemes() {
        assert!(validate_web_url("https://example.org/").is_ok());
        assert!(validate_web_url("http://localhost:4321/").is_ok());
        for bad in [
            "javascript:alert(1)",
            "data:text/html,hi",
            "file:///tmp/a.html",
            "blob:https://example.org/x",
            "tauri://localhost",
            "https://u:p@example.org/",
            "not a url",
            "http://",
        ] {
            assert!(validate_web_url(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn search_templates_are_https_single_placeholders_and_build_once() {
        assert_eq!(known_search_engine(DEFAULT_SEARCH_TEMPLATE), "bing");
        assert_eq!(known_search_engine(GOOGLE_SEARCH_TEMPLATE), "google");
        assert_eq!(
            known_search_engine(DUCKDUCKGO_SEARCH_TEMPLATE),
            "duckduckgo"
        );
        assert_eq!(
            known_search_engine("https://search.example.org/?q={query}"),
            "custom"
        );
        let custom = "https://search.example.org/find?q={query}&lang=zh";
        let url = build_search_url(custom, "a b&c%").unwrap().to_string();
        assert_eq!(
            url,
            "https://search.example.org/find?q=a%20b%26c%25&lang=zh"
        );
        for bad in [
            "http://www.bing.com/search?q={query}",
            "https://example.org/search?q={query}&q2={query}",
            "https://example.org/search?q={query}{query}",
            "https://example.org/search?q={query}#frag",
            "https://user:pass@example.org/?q={query}",
            "https://example.org/search?q={query",
            "https://example.org/search?q=hello",
            "https://example.org/{query}",
        ] {
            assert!(
                validate_search_template(bad).is_err(),
                "should reject template {bad:?}"
            );
        }
    }

    #[test]
    fn normalization_drops_fragments_and_default_ports() {
        assert_eq!(
            normalize_url_key("HTTPS://Example.ORG:443/a?b=1#frag").unwrap(),
            "https://example.org/a?b=1"
        );
        assert_eq!(
            normalize_url_key("http://example.org:80/").unwrap(),
            "http://example.org/"
        );
        assert_eq!(
            display_host("https://Example.ORG/x").as_deref(),
            Some("example.org")
        );
    }

    #[test]
    fn reserved_local_ports_honor_environment_control() {
        let url = Url::parse("http://127.0.0.1:1980/").unwrap();
        assert!(is_reserved_address(&url));
        let allowed = Url::parse("http://127.0.0.1:3000/").unwrap();
        assert!(!is_reserved_address(&allowed));
        let url = Url::parse("http://taomni-preview.localhost/x").unwrap();
        assert!(is_reserved_address(&url));
    }

    #[test]
    fn download_filenames_strip_directories_and_platform_hazards() {
        assert_eq!(sanitize_download_filename("../../etc/passwd"), "passwd");
        assert_eq!(
            sanitize_download_filename("C:\\temp\\report.pdf"),
            "report.pdf"
        );
        assert_eq!(sanitize_download_filename("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_download_filename("bad:name?.txt"), "badname.txt");
        assert_eq!(sanitize_download_filename(".."), "download");
        assert_eq!(sanitize_download_filename("   "), "download");
        assert!(sanitize_download_filename(&"a".repeat(400)).chars().count() <= 160);
    }
}
