use super::*;
use reqwest::header::HeaderName;

fn name(value: &'static str) -> HeaderName {
    HeaderName::from_static(value)
}

use super::*;

#[test]
fn content_range_parser_accepts_full_partial_and_unsatisfied_forms() {
    assert_eq!(
        parse_content_range("bytes 0-9/10"),
        Some(ContentRange::Range {
            start: 0,
            end: 9,
            total: Some(10)
        })
    );
    assert_eq!(
        parse_content_range("bytes 5-9/*"),
        Some(ContentRange::Range {
            start: 5,
            end: 9,
            total: None
        })
    );
    assert_eq!(
        parse_content_range("bytes */10"),
        Some(ContentRange::Unsatisfied { total: Some(10) })
    );
    assert_eq!(
        parse_content_range("bytes 5-4/10"),
        None,
        "end before start is invalid"
    );
    assert_eq!(
        parse_content_range("bytes 0-10/10"),
        None,
        "end past total is invalid"
    );
    assert_eq!(parse_content_range("items 0-1/2"), None);
    assert_eq!(parse_content_range("bytes 0-9/abc"), None);
}

#[test]
fn digest_headers_parse_structured_legacy_base64_and_hex() {
    let hex = "ab".repeat(32);
    let b64 = STANDARD.encode([0xabu8; 32]);
    for value in [
        format!("sha-256=:{b64}:"),
        format!("sha-256={b64}"),
        format!("SHA-256={hex}"),
        format!("md5=:AAAA:, sha-256=:{b64}:"),
    ] {
        let mut headers = HeaderMap::new();
        headers.insert(name("content-digest"), value.parse().unwrap());
        assert_eq!(
            read_digest_sha256(&headers).unwrap().as_deref(),
            Some(hex.as_str()),
            "value {value}"
        );
    }
    let mut legacy = HeaderMap::new();
    legacy.insert(name("digest"), format!("SHA-256={b64}").parse().unwrap());
    assert_eq!(
        read_digest_sha256(&legacy).unwrap().as_deref(),
        Some(hex.as_str())
    );
}

#[test]
fn digest_headers_ignore_unknown_algorithms_and_reject_malformed_sha256() {
    let mut headers = HeaderMap::new();
    headers.insert(name("content-digest"), "md5=:AAAA:".parse().unwrap());
    assert_eq!(read_digest_sha256(&headers).unwrap(), None);

    let mut bad = HeaderMap::new();
    bad.insert(
        name("content-digest"),
        "sha-256=:not-base64!".parse().unwrap(),
    );
    let error = read_digest_sha256(&bad).unwrap_err();
    assert_eq!(error.code, ErrorCode::IntegrityFailed);
    assert_eq!(error.detail_id.as_deref(), Some("digest-invalid"));

    let mut conflict = HeaderMap::new();
    conflict.insert(
        name("content-digest"),
        format!("sha-256=:{}:", STANDARD.encode([1u8; 32]))
            .parse()
            .unwrap(),
    );
    conflict.insert(
        name("digest"),
        format!("sha-256={}", STANDARD.encode([2u8; 32]))
            .parse()
            .unwrap(),
    );
    let error = read_digest_sha256(&conflict).unwrap_err();
    assert_eq!(error.detail_id.as_deref(), Some("digest-conflict"));
}

#[test]
fn strong_etag_rules_reject_weak_and_malformed_tags() {
    assert!(is_strong_etag("\"abc\""));
    assert!(is_strong_etag("\"\""));
    assert!(!is_strong_etag("W/\"abc\""));
    assert!(!is_strong_etag("abc"));
    assert!(!is_strong_etag("\"a\"b\""));
    assert!(!is_strong_etag("\""));
}

#[test]
fn driver_digest_hints_accept_hex_base64_or_prefixed_and_ignore_garbage() {
    let hex = "cd".repeat(32);
    let b64 = STANDARD.encode([0xcdu8; 32]);
    assert_eq!(normalize_digest_hint(&hex), Some(hex.clone()));
    assert_eq!(normalize_digest_hint(&b64), Some(hex.clone()));
    assert_eq!(
        normalize_digest_hint(&format!("sha-256=:{b64}:")),
        Some(hex)
    );
    assert_eq!(normalize_digest_hint("not-a-digest"), None);
    assert_eq!(normalize_digest_hint(""), None);
}

#[test]
fn encodings_normalize_identity_and_reject_other_codings() {
    let mut headers = HeaderMap::new();
    headers.insert(name("content-encoding"), "identity".parse().unwrap());
    assert_eq!(normalized_encoding(&headers), None);
    headers.insert(name("content-encoding"), "gzip, br".parse().unwrap());
    assert_eq!(normalized_encoding(&headers).as_deref(), Some("gzip,br"));
}

#[test]
fn content_type_essence_comparison_ignores_parameters() {
    assert!(same_content_type("Text/Plain; charset=UTF-8", "text/plain"));
    assert!(!same_content_type("text/plain", "application/octet-stream"));
}

#[test]
fn status_mapping_distinguishes_auth_gone_and_transient_errors() {
    assert!(matches!(
        status_failure(401),
        Some(StatusFailure::NeedsSource(_))
    ));
    assert!(matches!(
        status_failure(403),
        Some(StatusFailure::NeedsSource(_))
    ));
    let gone = match status_failure(404) {
        Some(StatusFailure::Failed(error)) => error,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(gone.code, ErrorCode::NotFound);
    assert!(!gone.retryable);
    let server = match status_failure(503) {
        Some(StatusFailure::Failed(error)) => error,
        other => panic!("unexpected {other:?}"),
    };
    assert!(server.retryable);
    assert_eq!(server.detail_id.as_deref(), Some("http-503"));
    assert!(status_failure(206).is_none());
}

#[test]
fn redirect_targets_must_stay_http_and_non_reserved() {
    let url = |raw: &str| reqwest::Url::parse(raw).unwrap();
    assert!(redirect_target_allowed(&url("https://example.org/a")).is_ok());
    assert_eq!(
        redirect_target_allowed(&url("file:///etc/passwd")),
        Err("redirect-scheme")
    );
    assert_eq!(
        redirect_target_allowed(&url("https://tauri.localhost/x")),
        Err("redirect-reserved")
    );
    assert_eq!(
        redirect_target_allowed(&url("https://user:pass@example.org/")),
        Err("redirect-credentials")
    );
}
