//! Unit tests for pure navigation, new-window, download-metadata and layout rules.

use super::*;

mod tests {
    use super::*;

    #[test]
    fn navigation_allows_http_and_reserved_rules() {
        assert_eq!(
            classify_navigation_url("https://example.org/a?b=1"),
            NavigationVerdict::Allow
        );
        assert_eq!(
            classify_navigation_url("http://localhost:3000/dev"),
            NavigationVerdict::Allow
        );
        for blocked in [
            "http://tauri.localhost/",
            "https://ipc.localhost/x",
            "http://localhost:1980/",
            "http://169.254.169.254/latest/meta-data/",
        ] {
            assert!(
                matches!(
                    classify_navigation_url(blocked),
                    NavigationVerdict::Blocked {
                        reason: "reserved-address",
                        ..
                    }
                ),
                "{blocked}"
            );
        }
    }

    #[test]
    fn http_navigation_admission_agrees_with_committed_url_validation() {
        let oversized = format!("https://example.org/{}", "x".repeat(policy::MAX_URL_LENGTH));
        for raw in [
            "https://example.org/",
            "http://localhost:3000/dev",
            "https://user:password@example.org/",
            "https://example.org/a\npath",
            "https://tauri.localhost/",
            oversized.as_str(),
        ] {
            assert_eq!(
                classify_navigation_url(raw) == NavigationVerdict::Allow,
                validate_target_url(raw).is_ok(),
                "HTTP admission and commit validation must agree"
            );
        }
    }

    #[test]
    fn navigation_blocks_internal_schemes_and_reports_external_protocols() {
        for blocked in [
            "file:///etc/passwd",
            "data:text/html,<b>x</b>",
            "javascript:alert(1)",
            "blob:https://example.org/id",
            "tauri://localhost/index.html",
            "taomni-preview://localhost/x",
            "taomni-plugin://p/x",
            "asset://localhost/x",
            "ipc://localhost/x",
            "ws://example.org/socket",
            "ftp://example.org/a",
            "about:version",
        ] {
            assert!(
                matches!(
                    classify_navigation_url(blocked),
                    NavigationVerdict::Blocked {
                        reason: "unsupported-scheme",
                        ..
                    }
                ),
                "{blocked}"
            );
        }
        for (external, scheme) in [
            ("mailto:a@example.com", "mailto"),
            ("tel:+123456", "tel"),
            ("myapp://open?id=1", "myapp"),
        ] {
            assert_eq!(
                classify_navigation_url(external),
                NavigationVerdict::External {
                    scheme: scheme.into()
                }
            );
        }
        assert_eq!(
            classify_navigation_url("about:blank"),
            NavigationVerdict::AllowBlank
        );
        assert_eq!(
            classify_navigation_url("about:srcdoc"),
            NavigationVerdict::AllowBlank
        );
        assert!(matches!(
            classify_navigation_url("not a url"),
            NavigationVerdict::Blocked { .. }
        ));
    }

    fn action(uri: &str, method: &str, gesture: bool, nav: WindowNavType) -> NewWindowAction {
        NewWindowAction {
            uri: uri.into(),
            method: method.into(),
            user_gesture: gesture,
            is_redirect: false,
            nav_type: nav,
        }
    }

    #[test]
    fn new_window_requests_only_gesture_get_links_and_blocks_post_and_openers() {
        let ok = classify_new_window(&action(
            "https://example.org/a",
            "GET",
            true,
            WindowNavType::Link,
        ));
        assert_eq!(
            ok,
            NewWindowVerdict::Request {
                url: "https://example.org/a".into(),
                method: "GET".into(),
                user_gesture: true
            }
        );
        let post = classify_new_window(&action(
            "https://example.org/form",
            "POST",
            true,
            WindowNavType::Form,
        ));
        assert_eq!(
            post,
            NewWindowVerdict::Blocked {
                url: "https://example.org/form".into(),
                reason: "post"
            }
        );
        let no_gesture = classify_new_window(&action(
            "https://example.org/a",
            "GET",
            false,
            WindowNavType::Link,
        ));
        assert!(matches!(
            no_gesture,
            NewWindowVerdict::Blocked {
                reason: "popup",
                ..
            }
        ));
        // WebKitGTK reports gesture=1 even for ungated script popups; the
        // navigation type still blocks every `window.open` as a popup.
        let script_popup = classify_new_window(&action(
            "https://example.org/oauth",
            "GET",
            true,
            WindowNavType::Other,
        ));
        assert!(matches!(
            script_popup,
            NewWindowVerdict::Blocked {
                reason: "popup",
                ..
            }
        ));
        let reserved = classify_new_window(&action(
            "http://tauri.localhost/",
            "GET",
            true,
            WindowNavType::Link,
        ));
        assert!(matches!(
            reserved,
            NewWindowVerdict::Blocked {
                reason: "reserved-address",
                ..
            }
        ));
        let mailto = classify_new_window(&action(
            "mailto:a@example.com",
            "GET",
            true,
            WindowNavType::Link,
        ));
        assert_eq!(
            mailto,
            NewWindowVerdict::External {
                scheme: "mailto".into()
            }
        );
        let blank = classify_new_window(&action("about:blank", "GET", true, WindowNavType::Other));
        assert!(matches!(blank, NewWindowVerdict::Blocked { .. }));
        let mut redirect = action("https://example.org/a", "GET", true, WindowNavType::Link);
        redirect.is_redirect = true;
        assert!(matches!(
            classify_new_window(&redirect),
            NewWindowVerdict::Blocked {
                reason: "redirect",
                ..
            }
        ));
        let other_method = classify_new_window(&action(
            "https://example.org/a",
            "DELETE",
            true,
            WindowNavType::Link,
        ));
        assert!(matches!(
            other_method,
            NewWindowVerdict::Blocked {
                reason: "non-get",
                ..
            }
        ));
    }

    #[test]
    fn missing_or_unknown_new_window_method_is_blocked_not_guessed_get() {
        // Windows WebView2 cannot expose the request method; a user gesture
        // alone must never turn a cross-window form/POST into a GET tab.
        for method in ["", "UNKNOWN", "unknown", "  "] {
            for nav in [
                WindowNavType::Link,
                WindowNavType::Form,
                WindowNavType::Other,
            ] {
                assert_eq!(
                    classify_new_window(&action("https://example.org/form", method, true, nav)),
                    NewWindowVerdict::Blocked {
                        url: "https://example.org/form".into(),
                        reason: "unknown-method",
                    },
                    "method {method:?} nav {nav:?}"
                );
            }
        }
        // Cross-window form POST is still blocked as POST, never downgraded.
        assert_eq!(
            classify_new_window(&action(
                "https://example.org/form",
                "POST",
                true,
                WindowNavType::Form
            )),
            NewWindowVerdict::Blocked {
                url: "https://example.org/form".into(),
                reason: "post",
            }
        );
    }

    #[test]
    fn load_failures_map_to_stable_error_codes_without_urls() {
        let cancelled = map_load_failure(LoadFailureKind::Cancelled, false);
        assert_eq!(cancelled.code, ErrorCode::Cancelled);
        let tls = map_load_failure(LoadFailureKind::Tls, true);
        assert_eq!(tls.code, ErrorCode::TlsFailed);
        assert!(!tls.retryable);
        let timeout = map_load_failure(LoadFailureKind::Timeout, true);
        assert_eq!(timeout.code, ErrorCode::Timeout);
        let policy_fail = map_load_failure(LoadFailureKind::Policy, false);
        assert_eq!(policy_fail.code, ErrorCode::PolicyDenied);
        assert_eq!(policy_fail.detail_id.as_deref(), Some("navigation-blocked"));
        let proxied = map_load_failure(LoadFailureKind::Network, true);
        assert_eq!(proxied.code, ErrorCode::ProxyFailed);
        assert!(proxied.detail_id.as_deref().unwrap().starts_with("proxy"));
        let direct = map_load_failure(LoadFailureKind::Network, false);
        assert_eq!(direct.code, ErrorCode::Unavailable);
        for error in [&cancelled, &tls, &timeout, &policy_fail, &proxied, &direct] {
            assert!(error.message.is_none());
            assert!(!error.detail_id.as_deref().unwrap_or("").contains("http"));
        }
    }

    #[test]
    fn zoom_is_clamped_and_non_finite_rejected() {
        assert_eq!(clamp_zoom(0.1).unwrap(), MIN_ZOOM);
        assert_eq!(clamp_zoom(9.0).unwrap(), MAX_ZOOM);
        assert_eq!(clamp_zoom(1.25).unwrap(), 1.25);
        assert_eq!(
            clamp_zoom(f64::NAN).unwrap_err().code,
            ErrorCode::Unsupported
        );
    }

    #[test]
    fn layout_hides_for_unmapped_iconified_invisible_and_empty_rects() {
        let rect = BrowserRect {
            x: 10.0,
            y: 20.5,
            width: 640.0,
            height: 360.0,
        };
        let layout = WindowLayout {
            rect: rect.clone(),
            visible: true,
        };
        assert_eq!(
            effective_layout(Some(&layout), true, false),
            Some((10, 21, 640, 360))
        );
        assert_eq!(effective_layout(Some(&layout), false, false), None);
        assert_eq!(effective_layout(Some(&layout), true, true), None);
        assert_eq!(effective_layout(None, true, false), None);
        let hidden = WindowLayout {
            rect,
            visible: false,
        };
        assert_eq!(effective_layout(Some(&hidden), true, false), None);
        let empty = WindowLayout {
            rect: BrowserRect {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 100.0,
            },
            visible: true,
        };
        assert_eq!(effective_layout(Some(&empty), true, false), None);
        let negative = WindowLayout {
            rect: BrowserRect {
                x: -1.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            },
            visible: true,
        };
        assert_eq!(effective_layout(Some(&negative), true, false), None);
    }

    #[test]
    fn digest_parses_classic_and_structured_sha256() {
        // SHA-256("abc") = ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(
            parse_digest_sha256("sha-256=ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=").as_deref(),
            Some(expected)
        );
        assert_eq!(
            parse_digest_sha256(
                "sha-512=AAAA, SHA-256=:ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=:"
            )
            .as_deref(),
            Some(expected)
        );
        assert_eq!(parse_digest_sha256("md5=abc").as_deref(), None);
        assert_eq!(parse_digest_sha256("sha-256=not-base64!!").as_deref(), None);
        assert_eq!(parse_digest_sha256("").as_deref(), None);
    }

    #[test]
    fn download_names_are_sanitized_and_content_length_parsed() {
        assert_eq!(
            download_file_name(Some("../../etc/passwd"), "https://example.org/x"),
            "passwd"
        );
        assert_eq!(
            download_file_name(Some("report.pdf"), "https://example.org/x"),
            "report.pdf"
        );
        assert_eq!(
            download_file_name(
                None,
                "https://example.org/files/data%20set.zip?token=secret"
            ),
            "data%20set.zip"
        );
        assert_eq!(download_file_name(None, "https://example.org/"), "download");
        assert_eq!(
            download_file_name(Some(""), "https://example.org/a.txt"),
            "a.txt"
        );
        assert_eq!(parse_content_length(Some("2048")), Some(2048));
        assert_eq!(parse_content_length(Some("0")), None);
        assert_eq!(parse_content_length(Some("nope")), None);
        assert_eq!(parse_content_length(None), None);
    }

    #[test]
    fn target_url_validation_is_strict() {
        assert_eq!(
            validate_target_url("https://example.org/x").unwrap(),
            "https://example.org/x"
        );
        assert_eq!(
            validate_target_url("http://tauri.localhost/")
                .unwrap_err()
                .code,
            ErrorCode::PolicyDenied
        );
        assert_eq!(
            validate_target_url("javascript:alert(1)").unwrap_err().code,
            ErrorCode::InvalidUrl
        );
        assert_eq!(
            validate_target_url("https://u:p@example.org/")
                .unwrap_err()
                .code,
            ErrorCode::InvalidUrl
        );
    }
}
