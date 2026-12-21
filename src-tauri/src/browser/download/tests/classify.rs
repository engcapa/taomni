//! Pure interception classification tests (R08). No GTK/WebKit or network:
//! every rule that decides managed-GET vs engine-managed vs rejected is
//! audited here.

use crate::browser::download::classify::{
    CookieScope, DownloadMetadata, DownloadPlan, InterceptionDecision as Decision,
    InterceptionFacts, classify_interception, cookie_applies_to_url, download_like_url,
    login_like_url, normalized_url_key, one_time_url, plan_interception, plan_with_chain_evidence,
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

fn metadata_with_digest() -> DownloadMetadata {
    DownloadMetadata {
        etag: Some("\"v1\"".into()),
        last_modified: Some("Wed, 16 Dec 2026 00:00:00 GMT".into()),
        digest_sha256: Some("ab".repeat(32)),
        size: Some(2048),
    }
}

#[test]
fn native_event_plan_replays_only_a_complete_anonymous_public_get() {
    let facts = anonymous_get();
    let plan = plan_interception(&facts, Some(false), &metadata_with_digest(), true);
    let DownloadPlan::ManagedGet(event) = plan else {
        panic!("complete anonymous public GET must map to ManagedGet");
    };
    assert_eq!(event.method, "GET");
    assert_eq!(event.url, FILE_URL);
    assert_eq!(event.final_url.as_deref(), Some(FILE_URL));
    assert_eq!(event.status, Some(200));
    assert_eq!(event.mime.as_deref(), Some("application/octet-stream"));
    assert_eq!(event.size, Some(2048));
    assert_eq!(event.etag.as_deref(), Some("\"v1\""));
    assert!(event.digest_sha256.is_some());
}

#[test]
fn unverified_redirect_history_never_replays_even_when_urls_match() {
    let mut facts = anonymous_get();
    let metadata = metadata_with_digest();
    for cookies in [None, Some(false)] {
        assert!(matches!(
            plan_with_chain_evidence(&facts, cookies, &metadata, true, false),
            DownloadPlan::EngineManaged {
                reason: "redirect-chain-unknown",
                facts: event,
            } if event.method == "GET" && event.final_url.as_deref() == Some(FILE_URL)
        ));
    }
    assert!(matches!(
        plan_with_chain_evidence(&facts, Some(false), &metadata, false, false),
        DownloadPlan::Reject {
            reason: "engine-unavailable"
        }
    ));
    // Only separately verified complete chain evidence preserves replay.
    assert!(matches!(
        plan_with_chain_evidence(&facts, Some(false), &metadata, true, true),
        DownloadPlan::ManagedGet(_)
    ));
    facts.status = Some(403);
    assert_eq!(
        plan_with_chain_evidence(&facts, None, &metadata, true, false),
        DownloadPlan::Reject {
            reason: "auth-required"
        }
    );
    facts.status = Some(200);
    facts.content_type = Some("text/html".into());
    facts.has_content_disposition = false;
    assert_eq!(
        plan_with_chain_evidence(&facts, None, &metadata, true, false),
        DownloadPlan::Reject {
            reason: "login-page"
        }
    );
}

#[test]
fn windows_missing_method_final_url_status_or_mime_never_becomes_managed_get() {
    // Windows WebView2 could not expose the request method: event keeps
    // UNKNOWN and the request stays engine-owned.
    let mut facts = anonymous_get();
    facts.method = None;
    let plan = plan_interception(&facts, Some(false), &metadata_with_digest(), true);
    let DownloadPlan::EngineManaged {
        reason,
        facts: event,
    } = plan
    else {
        panic!("unknown method must stay engine-owned");
    };
    assert_eq!(reason, "unknown-method");
    assert_eq!(event.method, "UNKNOWN");

    // Missing final URL (response event did not expose the final URI).
    let mut facts = anonymous_get();
    facts.final_url = None;
    let plan = plan_interception(&facts, Some(false), &metadata_with_digest(), true);
    let DownloadPlan::EngineManaged {
        reason,
        facts: event,
    } = plan
    else {
        panic!("missing final URL must never become ManagedGet");
    };
    assert_eq!(reason, "unknown-final-url");
    assert_eq!(event.final_url, None);
    assert_eq!(event.method, "GET");

    // Missing status or MIME means the response identity is unproven.
    for (facts, expected) in [
        (
            {
                let mut value = anonymous_get();
                value.status = None;
                value
            },
            "unknown-status",
        ),
        (
            {
                let mut value = anonymous_get();
                value.content_type = None;
                value
            },
            "unknown-content-type",
        ),
    ] {
        let plan = plan_interception(&facts, Some(false), &metadata_with_digest(), true);
        assert!(matches!(
            plan,
            DownloadPlan::EngineManaged { reason, .. } if reason == expected
        ));
    }
}

#[test]
fn same_length_identity_download_never_replays_as_anonymous_get() {
    let metadata = DownloadMetadata {
        etag: None,
        last_modified: None,
        digest_sha256: None,
        size: Some(2048),
    };
    // Equal length to the anonymous case, but any identity evidence routes the
    // download to the native single response. Length alone never proves the
    // anonymous representation.
    for (facts, site_cookies, reason) in [
        (
            {
                let mut value = anonymous_get();
                value.request_has_credentials = true;
                value
            },
            Some(false),
            "request-credentials",
        ),
        (
            {
                let mut value = anonymous_get();
                value.response_sets_cookie = true;
                value
            },
            Some(false),
            "set-cookie",
        ),
        (anonymous_get(), Some(true), "site-cookies"),
        (
            {
                let mut value = anonymous_get();
                value.request_url = "https://example.org/download/report.bin?token=opaque".into();
                value.final_url = Some(value.request_url.clone());
                value
            },
            Some(false),
            "one-time-url",
        ),
    ] {
        let plan = plan_interception(&facts, site_cookies, &metadata, true);
        assert!(
            matches!(
                plan,
                DownloadPlan::EngineManaged { reason: actual, .. } if actual == reason
            ),
            "expected {reason}, got {plan:?}"
        );
    }
}

#[test]
fn missing_content_length_still_replays_proven_public_get() {
    let facts = anonymous_get();
    let metadata = DownloadMetadata {
        size: None,
        ..Default::default()
    };
    let plan = plan_interception(&facts, Some(false), &metadata, true);
    let DownloadPlan::ManagedGet(event) = plan else {
        panic!("proven public GET without length must stay replayable");
    };
    assert_eq!(event.size, None);
}

#[test]
fn login_redirect_and_one_time_final_url_stay_non_replayable() {
    let mut facts = anonymous_get();
    facts.request_url = "https://example.org/auth/download".into();
    facts.final_url = Some("https://example.org/login?next=/auth/download".into());
    facts.content_type = Some("text/html; charset=utf-8".into());
    let plan = plan_interception(&facts, Some(true), &metadata_with_digest(), true);
    assert_eq!(
        plan,
        DownloadPlan::Reject {
            reason: "login-page"
        }
    );

    // A clean request URL that redirects to a signed/CDN URL is engine-owned.
    let mut facts = anonymous_get();
    facts.request_url = "https://example.org/export".into();
    facts.final_url = Some("https://cdn.example.net/file?sig=opaque".into());
    let plan = plan_interception(&facts, Some(false), &metadata_with_digest(), true);
    assert!(matches!(
        plan,
        DownloadPlan::EngineManaged { reason, facts: event }
            if reason == "one-time-url"
                && event.final_url.as_deref()
                    == Some("https://cdn.example.net/file?sig=opaque")
    ));
}

#[test]
fn native_adapters_without_engine_capture_reject_instead_of_guessing_get() {
    let mut facts = anonymous_get();
    facts.method = Some("POST".into());
    let plan = plan_interception(&facts, Some(false), &metadata_with_digest(), false);
    assert_eq!(
        plan,
        DownloadPlan::Reject {
            reason: "engine-unavailable"
        }
    );

    let facts = anonymous_get();
    // Unproven site identity (cookie probe unavailable) also fails closed when
    // no native single-response capture exists.
    let plan = plan_interception(&facts, None, &metadata_with_digest(), false);
    assert_eq!(
        plan,
        DownloadPlan::Reject {
            reason: "site-identity-unknown"
        }
    );
    let plan = plan_interception(&facts, None, &metadata_with_digest(), true);
    assert!(matches!(
        plan,
        DownloadPlan::EngineManaged { reason, .. } if reason == "site-identity-unknown"
    ));
}

#[test]
fn cookie_scope_matching_is_conservative_and_host_bounded() {
    let scope = |domain: &str, path: &str, secure: bool| CookieScope {
        domain: domain.into(),
        path: path.into(),
        secure,
    };
    assert!(cookie_applies_to_url(
        &scope(".example.org", "/download", true),
        "https://files.example.org/download/report.bin"
    ));
    assert!(cookie_applies_to_url(
        &scope("example.org", "/", false),
        "https://example.org/download/report.bin"
    ));
    assert!(!cookie_applies_to_url(
        &scope("example.org", "/", false),
        "https://notexample.org/download/report.bin"
    ));
    assert!(!cookie_applies_to_url(
        &scope("example.org", "/other", false),
        "https://example.org/download/report.bin"
    ));
    assert!(!cookie_applies_to_url(
        &scope("example.org", "/", true),
        "http://example.org/download/report.bin"
    ));
    assert!(cookie_applies_to_url(
        &scope("example.org", "", false),
        "https://example.org/download/report.bin"
    ));
}

#[test]
fn macos_original_request_and_final_response_map_to_shared_decision() {
    // Generic positive replay model: a separately proven complete chain and
    // anonymous request preserve validators. WKDownload endpoint equality alone
    // is not that proof (covered by unverified_redirect_history test).
    let mut facts = anonymous_get();
    facts.request_url = "https://example.org/files/report.bin".into();
    facts.final_url = Some("https://example.org/files/report.bin".into());
    let metadata = metadata_with_digest();
    let plan = plan_with_chain_evidence(&facts, Some(false), &metadata, true, true);
    let DownloadPlan::ManagedGet(event) = plan else {
        panic!("verified complete anonymous GET should replay");
    };
    assert_eq!(event.method, "GET");
    assert_eq!(event.final_url.as_deref(), Some(facts.request_url.as_str()));
    assert_eq!(event.size, Some(2048));
    assert_eq!(event.etag.as_deref(), Some("\"v1\""));
    assert_eq!(
        event.last_modified.as_deref(),
        Some("Wed, 16 Dec 2026 00:00:00 GMT")
    );
    assert!(event.digest_sha256.is_some());

    // A form POST keeps POST and never becomes a replayable GET; the native
    // single response owns it.
    let mut post = anonymous_get();
    post.method = Some("POST".into());
    let plan = plan_interception(&post, Some(false), &metadata, true);
    assert!(matches!(
        plan,
        DownloadPlan::EngineManaged {
            reason: "non-get",
            facts: event,
        } if event.method == "POST"
    ));

    // Final response URL differs from the requested URL: redirect evidence
    // keeps the original request engine-owned and records the final URI.
    let mut redirected = anonymous_get();
    redirected.request_url = "https://example.org/start.bin".into();
    redirected.final_url = Some("https://cdn.example.net/report.bin".into());
    let plan = plan_interception(&redirected, Some(false), &metadata, true);
    assert!(matches!(
        plan,
        DownloadPlan::EngineManaged {
            reason: "redirect",
            facts: event,
        } if event.final_url.as_deref() == Some("https://cdn.example.net/report.bin")
    ));

    // Redirected 200 HTML login page is rejected before any offer/task.
    let mut login = anonymous_get();
    login.request_url = "https://example.org/auth/export".into();
    login.final_url = Some("https://example.org/login?next=/auth/export".into());
    login.content_type = Some("text/html; charset=utf-8".into());
    assert_eq!(
        plan_interception(&login, Some(true), &metadata, true),
        DownloadPlan::Reject {
            reason: "login-page"
        }
    );
}
