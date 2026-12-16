//! Pure interception classification tests (R08). No GTK/WebKit or network:
//! every rule that decides managed-GET vs engine-managed vs rejected is
//! audited here.

use crate::browser::download::classify::{
    InterceptionDecision as Decision, InterceptionFacts, classify_interception, download_like_url,
    login_like_url, normalized_url_key, one_time_url,
};

const FILE_URL: &str = "https://example.org/download/report.bin";

fn anonymous_get() -> InterceptionFacts {
    InterceptionFacts {
        method: Some("GET".into()),
        request_url: FILE_URL.into(),
        final_url: Some(FILE_URL.into()),
        status: Some(200),
        content_type: Some("application/octet-stream".into()),
        request_has_credentials: false,
        response_sets_cookie: false,
        has_content_disposition: true,
    }
}

#[test]
fn anonymous_public_get_probes_cookies_then_replays_only_without_cookies() {
    let facts = anonymous_get();
    assert_eq!(classify_interception(&facts, None), Decision::ProbeCookies);
    assert_eq!(
        classify_interception(&facts, Some(false)),
        Decision::ManagedGet
    );
    assert_eq!(
        classify_interception(&facts, Some(true)),
        Decision::EngineManaged {
            reason: "site-cookies"
        }
    );
}

#[test]
fn credentials_redirect_one_time_and_unknown_methods_stay_engine_owned() {
    let mut facts = anonymous_get();
    facts.request_has_credentials = true;
    assert_eq!(
        classify_interception(&facts, None),
        Decision::EngineManaged {
            reason: "request-credentials"
        }
    );

    let mut facts = anonymous_get();
    facts.response_sets_cookie = true;
    assert_eq!(
        classify_interception(&facts, None),
        Decision::EngineManaged {
            reason: "set-cookie"
        }
    );

    for method in [None, Some("POST"), Some("PUT"), Some("HEAD"), Some("")] {
        let mut facts = anonymous_get();
        facts.method = method.map(str::to_owned);
        assert_eq!(
            classify_interception(&facts, None),
            Decision::EngineManaged {
                reason: if method.is_some_and(|value| !value.is_empty()) {
                    "non-get"
                } else {
                    "unknown-method"
                }
            },
            "method {method:?} must never become a managed GET"
        );
    }

    for url in [
        "https://example.org/download?token=opaque",
        "https://example.org/download?sig=abc",
        "https://example.org/download?X-Amz-Signature=abc",
        "https://example.org/download?Expires=1",
        "https://example.org/download?sessionid=abc",
        "https://example.org/download?download_token=abc",
    ] {
        let mut facts = anonymous_get();
        facts.request_url = url.into();
        facts.final_url = Some(url.into());
        assert_eq!(
            classify_interception(&facts, None),
            Decision::EngineManaged {
                reason: "one-time-url"
            },
            "{url}"
        );
    }

    // Lower-case get is the same method; only exact GET is replayable.
    let mut facts = anonymous_get();
    facts.method = Some("get".into());
    assert_eq!(
        classify_interception(&facts, Some(false)),
        Decision::ManagedGet
    );

    // A redirect to a CDN/file target keeps redirect/site identity in the
    // engine (the final URL is part of the recorded identity).
    let mut facts = anonymous_get();
    facts.final_url = Some("https://cdn.example.net/report.bin".into());
    assert_eq!(
        classify_interception(&facts, None),
        Decision::EngineManaged { reason: "redirect" }
    );
}

#[test]
fn auth_failures_and_error_statuses_are_rejected_before_any_offer() {
    for status in [401, 403] {
        let mut facts = anonymous_get();
        facts.status = Some(status);
        assert_eq!(
            classify_interception(&facts, None),
            Decision::Reject {
                reason: "auth-required"
            },
            "status {status}"
        );
    }
    for status in [404, 410, 500, 503, 302, 304] {
        let mut facts = anonymous_get();
        facts.status = Some(status);
        assert_eq!(
            classify_interception(&facts, None),
            Decision::Reject {
                reason: "unsupported-response"
            },
            "status {status}"
        );
    }
    // Partial responses are engine-owned, never a replay candidate.
    let mut facts = anonymous_get();
    facts.status = Some(206);
    assert_eq!(
        classify_interception(&facts, None),
        Decision::EngineManaged {
            reason: "partial-response"
        }
    );
    // Invalid/credential/reserved URLs are rejected defensively.
    for url in [
        "",
        "file:///etc/passwd",
        "http://user:pass@example.org/x",
        "http://tauri.localhost/private",
        "http://169.254.169.254/latest/meta-data",
    ] {
        let mut facts = anonymous_get();
        facts.request_url = url.into();
        facts.final_url = None;
        assert_eq!(
            classify_interception(&facts, None),
            Decision::Reject {
                reason: "unsupported-response"
            },
            "{url}"
        );
    }
}

#[test]
fn redirect_to_login_html_is_rejected_even_with_attachment_headers() {
    let cases = [
        // Expired auth redirects a download endpoint to the login page.
        (
            "https://example.org/auth/download",
            "https://example.org/login?next=/auth/download",
            true,
        ),
        // A generic download URL redirecting to a plain login page.
        (
            "https://example.org/download/login-redirect",
            "https://example.org/login?next=/download/login-redirect",
            true,
        ),
        // A file-like endpoint redirecting to any HTML page (auth wall).
        ("https://example.org/export", "https://example.org/", true),
        // No attachment intent on the final HTML page.
        (
            "https://example.org/report",
            "https://example.org/report.html",
            false,
        ),
        // Hosted login form.
        (
            "https://example.org/files/report.bin",
            "https://accounts.example.org/signin",
            true,
        ),
    ];
    for (request_url, final_url, has_disposition) in cases {
        let facts = InterceptionFacts {
            method: Some("GET".into()),
            request_url: request_url.into(),
            final_url: Some(final_url.into()),
            status: Some(200),
            content_type: Some("text/html; charset=utf-8".into()),
            request_has_credentials: false,
            response_sets_cookie: false,
            has_content_disposition: has_disposition,
        };
        assert_eq!(
            classify_interception(&facts, None),
            Decision::Reject {
                reason: "login-page"
            },
            "{request_url} -> {final_url} (attachment {has_disposition})"
        );
    }
}

#[test]
fn user_intended_html_downloads_are_not_blanket_rejected() {
    // Direct public HTML download with attachment intent.
    let mut facts = anonymous_get();
    facts.request_url = "https://example.org/download/html".into();
    facts.final_url = Some(facts.request_url.clone());
    facts.content_type = Some("text/html; charset=utf-8".into());
    facts.has_content_disposition = true;
    assert_eq!(classify_interception(&facts, None), Decision::ProbeCookies);
    assert_eq!(
        classify_interception(&facts, Some(false)),
        Decision::ManagedGet
    );

    // `<a download>` of a direct HTML file without a Content-Disposition
    // header is not a login page when no site identity is in use.
    let mut facts = anonymous_get();
    facts.request_url = "https://example.org/report.html".into();
    facts.final_url = Some(facts.request_url.clone());
    facts.content_type = Some("text/html".into());
    facts.has_content_disposition = false;
    assert_eq!(
        classify_interception(&facts, Some(false)),
        Decision::ManagedGet
    );
    // With site cookies in use it is engine-owned, still not rejected.
    assert_eq!(
        classify_interception(&facts, Some(true)),
        Decision::EngineManaged {
            reason: "site-cookies"
        }
    );

    // Redirect to HTML with attachment intent on a non-file-like URL stays
    // engine-managed (the original response is the artifact).
    let facts = InterceptionFacts {
        method: Some("GET".into()),
        request_url: "https://example.org/report".into(),
        final_url: Some("https://example.org/report-v2.html".into()),
        status: Some(200),
        content_type: Some("text/html".into()),
        request_has_credentials: false,
        response_sets_cookie: false,
        has_content_disposition: true,
    };
    assert_eq!(
        classify_interception(&facts, None),
        Decision::EngineManaged { reason: "redirect" }
    );
}

#[test]
fn same_url_html_login_page_with_site_identity_is_rejected() {
    // Auth-gated `/download` that answers 200 with a login page at the same
    // URL while a session cookie is attached.
    let mut facts = anonymous_get();
    facts.request_url = "https://example.org/auth/download".into();
    facts.final_url = Some(facts.request_url.clone());
    facts.content_type = Some("text/html; charset=utf-8".into());
    facts.has_content_disposition = false;
    facts.request_has_credentials = true;
    assert_eq!(
        classify_interception(&facts, Some(true)),
        Decision::Reject {
            reason: "login-page"
        }
    );
    facts.request_has_credentials = false;
    assert_eq!(
        classify_interception(&facts, Some(true)),
        Decision::Reject {
            reason: "login-page"
        }
    );
    // Anonymous and non-download-like: no rejection, just conservative engine.
    facts.request_url = "https://example.org/report.html".into();
    facts.final_url = Some(facts.request_url.clone());
    assert_eq!(
        classify_interception(&facts, Some(true)),
        Decision::EngineManaged {
            reason: "site-cookies"
        }
    );
}

#[test]
fn url_helpers_detect_login_download_and_one_time_shapes() {
    for url in [
        "https://example.org/login",
        "https://example.org/signin?next=/x",
        "https://accounts.example.org/",
        "https://login.example.org/session",
        "https://example.org/oauth/authorize?client_id=1",
        "https://example.org/download?next=/x",
        "https://example.org/return?returnurl=/x",
    ] {
        assert!(login_like_url(url), "{url}");
    }
    assert!(!login_like_url("https://example.org/download/report.bin"));
    assert!(!login_like_url("https://example.org/report.html"));

    for url in [
        "https://example.org/download",
        "https://example.org/files/report",
        "https://example.org/report.pdf",
        "https://example.org/api/export?format=csv",
        "https://example.org/attachment/1",
    ] {
        assert!(download_like_url(url), "{url}");
    }
    assert!(!download_like_url("https://example.org/report.html"));
    assert!(!download_like_url("https://example.org/docs/report"));

    for url in [
        "https://example.org/file?token=abc",
        "https://example.org/file?sig=1",
        "https://example.org/file?signature=1",
        "https://example.org/file?expires=99",
        "https://example.org/file?X-Amz-Credential=abc",
        "https://example.org/file?code=123",
        "https://example.org/file?session=abc",
    ] {
        assert!(one_time_url(url), "{url}");
    }
    assert!(!one_time_url("https://example.org/file?format=csv&chunk=2"));

    // URL keys strip fragments and normalize; invalid/credential URLs are None.
    assert_eq!(
        normalized_url_key("HTTPS://Example.org:443/a#frag").as_deref(),
        Some("https://example.org/a")
    );
    assert_eq!(normalized_url_key("http://user:pass@example.org/a"), None);
    assert_eq!(normalized_url_key("not a url"), None);
}
