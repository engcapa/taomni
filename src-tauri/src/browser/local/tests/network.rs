//! Migrated strict-proxy network behavior and transport quota/redirect tests.
use super::{Fixture, OWNER, TestServer, body_text, http_ok, net_url, raw_response};
use crate::browser::local::transport::{MAX_RESOURCE, Network};
use crate::browser::local::{LocalOpened, protocol};
use crate::proxy::ResolvedProxy;
use base64::Engine;
use std::net::TcpListener;
use std::time::Duration;
use tauri::http::{Request, StatusCode};

/// Exercise the same one-document grant and token rotation as desktop consent;
/// tests have no general allow-private policy flag or special network client.
fn grant_local(f: &Fixture, s: &LocalOpened, target: &str) -> LocalOpened {
    let origin = url::Url::parse(target)
        .unwrap()
        .origin()
        .ascii_serialization();
    f.service
        .set_development_origin(OWNER, &s.tab_id, &s.preview.token, Some(&origin))
        .unwrap()
}

async fn get_net(url: &str, owner: &str) -> tauri::http::Response<Vec<u8>> {
    protocol::serve_async(
        Request::builder().uri(url).body(Vec::new()).unwrap(),
        Some(owner.to_string()),
    )
    .await
}

fn request_contains(request: &str, needle: &str) -> bool {
    request
        .lines()
        .next()
        .is_some_and(|line| line.contains(needle))
}

#[tokio::test]
async fn proxy_transport_rewrites_html_and_remote_relative_css_without_browser_credentials() {
    let server = TestServer::spawn(2, |_, request| {
        if request_contains(request, "/styles/app.css") {
            http_ok(
                "text/css",
                b"@import 'nested/theme.css'; body{background:url(../images/bg.png)}",
            )
        } else {
            http_ok("text/javascript", b"console.log('remote script')")
        }
    });
    let endpoint = server.endpoint.clone();
    let fixture = Fixture::new();
    let path = fixture.html(
        "index.html",
        &format!(
            "<link rel=stylesheet href='{endpoint}/styles/app.css'><img srcset='{endpoint}/a.png 1x, {endpoint}/b.png 2x'><script src='{endpoint}/app.js'></script>"
        ),
    );
    let session = fixture.open("network-rewrite", &path, true, true, "none", None);
    let session = grant_local(&fixture, &session, &endpoint);
    let local = super::get(&session.preview.url, OWNER);
    assert_eq!(local.status(), StatusCode::OK);
    let body = body_text(&local);
    assert!(body.contains("/_net/"));
    assert!(!body.contains(&format!("src=\"{endpoint}")));
    assert!(!body.contains(&format!("href='{endpoint}")));

    let css = get_net(
        &net_url(&session, &format!("{endpoint}/styles/app.css")),
        OWNER,
    )
    .await;
    assert_eq!(css.status(), StatusCode::OK);
    let css = body_text(&css);
    for expected in [
        format!("{endpoint}/styles/nested/theme.css"),
        format!("{endpoint}/images/bg.png"),
    ] {
        assert!(
            css.contains(&base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(expected)),
            "{css}"
        );
    }
    let js = get_net(&net_url(&session, &format!("{endpoint}/app.js")), OWNER).await;
    assert_eq!(js.status(), StatusCode::OK);
    assert_eq!(js.body().as_slice(), b"console.log('remote script')");

    fixture.service.close_tab("network-rewrite", OWNER).unwrap();
    let requests = server.join();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        let lowered = request.to_ascii_lowercase();
        assert!(!lowered.contains("authorization:"), "{request}");
        assert!(!lowered.contains("cookie:"), "{request}");
        assert!(!lowered.contains("referer:"), "{request}");
        assert!(!lowered.contains("origin:"), "{request}");
    }
}

#[tokio::test]
async fn network_is_opt_in_owner_scoped_and_credentialless_get_only() {
    let fixture = Fixture::new();
    let path = fixture.html("index.html", "<p>hello</p>");
    let blocked = fixture.open("blocked", &path, false, true, "app", None);
    let url = net_url(&blocked, "http://127.0.0.1:9/never");
    let response = get_net(&url, OWNER).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(body_text(&response).contains("Network is disabled"));
    fixture.service.close_tab("blocked", OWNER).unwrap();

    let session = fixture.open("network-validation", &path, true, true, "none", None);
    let rejected = vec![
        "file:///etc/passwd".to_string(),
        "ipc://localhost/x".to_string(),
        "http://user:pass@example.com/x".to_string(),
        "http://ipc.localhost/x".to_string(),
        "http://taomni-preview.localhost/x".to_string(),
        "http://tauri.localhost/x".to_string(),
        "http://asset.localhost/x".to_string(),
        "http://taomni.localhost/x".to_string(),
        "http://taomni-plugin.localhost/x".to_string(),
        "http://169.254.169.254/latest/meta-data".to_string(),
        "http://metadata.google.internal/x".to_string(),
        format!("{}/secret", crate::viewer::loopback::origin()),
    ];
    for target in &rejected {
        let response = get_net(&net_url(&session, target), OWNER).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{target}");
    }
    let url = net_url(&session, "http://127.0.0.1:9/never");
    assert_eq!(
        get_net(&url, "wrong-owner").await.status(),
        StatusCode::FORBIDDEN
    );
    let request = Request::builder()
        .method("POST")
        .uri(&url)
        .body(Vec::new())
        .unwrap();
    assert_eq!(
        protocol::serve_async(request, Some(OWNER.to_string()))
            .await
            .status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
    fixture
        .service
        .close_tab("network-validation", OWNER)
        .unwrap();
    assert_eq!(get_net(&url, OWNER).await.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn configured_proxy_failure_does_not_fall_back_to_reachable_direct_server() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let target = format!("http://{}/direct", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let unavailable_proxy = TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy_port = unavailable_proxy.local_addr().unwrap().port();
    drop(unavailable_proxy);
    let proxy = ResolvedProxy {
        kind: "http".into(),
        host: "127.0.0.1".into(),
        port: proxy_port,
        username: String::new(),
        password: String::new(),
    };
    let fixture = Fixture::new();
    let path = fixture.html("index.html", "<p>hello</p>");
    let session = fixture.open("proxy-failure", &path, true, true, "custom", Some(proxy));
    let session = grant_local(&fixture, &session, &target);
    let response = get_net(&net_url(&session, &target), OWNER).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(body_text(&response).contains("selected proxy"));
    assert!(listener.accept().is_err());
    fixture.service.close_tab("proxy-failure", OWNER).unwrap();
}

#[tokio::test]
async fn selected_http_proxy_receives_absolute_request_and_not_browser_auth() {
    let server = TestServer::spawn(2, |_, _| http_ok("text/plain", b"proxied"));
    let proxy_port = url::Url::parse(&server.endpoint).unwrap().port().unwrap();
    let proxy = ResolvedProxy {
        kind: "http".into(),
        host: "127.0.0.1".into(),
        port: proxy_port,
        username: String::new(),
        password: String::new(),
    };
    let fixture = Fixture::new();
    let path = fixture.html("index.html", "<p>hello</p>");
    let session = fixture.open(
        "proxy-success",
        &path,
        true,
        true,
        "custom",
        Some(proxy.clone()),
    );
    let unverified = get_net(&net_url(&session, "http://example.invalid/resource"), OWNER).await;
    assert_eq!(unverified.status(), StatusCode::FORBIDDEN);
    assert!(body_text(&unverified).contains("No direct connection or local DNS lookup"));
    // The existing proxy transport still sends the original authority, not
    // a locally resolved replacement. The preview only delegates known IPs.
    let compatibility =
        crate::viewer::network::resource_client(Some(&proxy), reqwest::redirect::Policy::none())
            .unwrap()
            .get("http://example.invalid/resource")
            .send()
            .await
            .unwrap();
    assert_eq!(compatibility.bytes().await.unwrap().as_ref(), b"proxied");
    let response = get_net(&net_url(&session, "http://203.0.113.42/resource"), OWNER).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.body().as_slice(), b"proxied");
    let requests = server.join();
    assert!(
        requests[0].starts_with("GET http://example.invalid/resource "),
        "{}",
        requests[0]
    );
    assert_eq!(requests.len(), 2);
    assert!(requests[1].starts_with("GET http://203.0.113.42/resource "));
    let lowered = requests.join("\n").to_ascii_lowercase();
    assert!(!lowered.contains("authorization:"));
    assert!(!lowered.contains("cookie:"));
    assert!(!lowered.contains("referer:"));
    fixture.service.close_tab("proxy-success", OWNER).unwrap();
}

#[tokio::test]
async fn closing_token_cancels_inflight_network_read() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/slow", listener.local_addr().unwrap());
    let fixture = Fixture::new();
    let path = fixture.html("index.html", "<p>hello</p>");
    let session = fixture.open("network-cancel", &path, true, true, "none", None);
    let session = grant_local(&fixture, &session, &endpoint);
    let url = net_url(&session, &endpoint);
    let tab_id = session.tab_id.clone();
    let request = tokio::spawn(async move { get_net(&url, OWNER).await });
    let (_stream, _) = tokio::time::timeout(Duration::from_secs(2), listener.accept())
        .await
        .unwrap()
        .unwrap();
    fixture.service.close_tab(&tab_id, OWNER).unwrap();
    let result = tokio::time::timeout(Duration::from_millis(500), request)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result.status(), StatusCode::FORBIDDEN);
    assert!(body_text(&result).contains("closed"));
}

#[tokio::test]
async fn oversized_network_responses_and_redirects_to_credentials_are_rejected() {
    let fixture = Fixture::new();
    let path = fixture.html("index.html", "<p>hello</p>");
    let mut session = fixture.open("network-limit", &path, true, true, "none", None);

    // 32 MiB content-length limit without streaming the body.
    let oversized = TestServer::spawn(1, |_, _| {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            MAX_RESOURCE + 1
        )
        .into_bytes()
    });
    session = grant_local(&fixture, &session, &oversized.endpoint);
    let response = get_net(
        &net_url(&session, &format!("{}/huge", oversized.endpoint)),
        OWNER,
    )
    .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(oversized.join().len(), 1);

    // Every redirect hop is re-validated; credential and reserved targets fail.
    for location in [
        "http://user:pass@example.com/secret".to_string(),
        "http://tauri.localhost/internal".to_string(),
        "http://169.254.169.254/latest/meta-data".to_string(),
        format!("{}/forbidden", crate::viewer::loopback::origin()),
    ] {
        let label = location.clone();
        let redirector = TestServer::spawn(1, move |_, _| {
            raw_response(
                "302 Found",
                &[("Location", &location[..]), ("Content-Type", "text/plain")],
                b"",
            )
        });
        session = grant_local(&fixture, &session, &redirector.endpoint);
        let request_url = format!("{}/start", redirector.endpoint);
        let response = get_net(&net_url(&session, &request_url), OWNER).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{label}");
        assert_eq!(redirector.join().len(), 1);
    }

    // A validated redirect to another local URL is followed with a fresh GET.
    let redirector = TestServer::spawn(2, |_, request| {
        if request_contains(request, "/start") {
            raw_response("302 Found", &[("Location", "/final")], b"")
        } else {
            http_ok("text/plain", b"redirected")
        }
    });
    session = grant_local(&fixture, &session, &redirector.endpoint);
    let response = get_net(
        &net_url(&session, &format!("{}/start", redirector.endpoint)),
        OWNER,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.body().as_slice(), b"redirected");
    let requests = redirector.join();
    assert_eq!(requests.len(), 2);
    assert!(requests[1].starts_with("GET /final "), "{}", requests[1]);

    // Redirect loops are capped.
    let loop_server = TestServer::spawn(6, |_, _| {
        raw_response("302 Found", &[("Location", "/loop")], b"")
    });
    session = grant_local(&fixture, &session, &loop_server.endpoint);
    let response = get_net(
        &net_url(&session, &format!("{}/loop", loop_server.endpoint)),
        OWNER,
    )
    .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(body_text(&response).contains("Too many HTML resource redirects"));
    assert_eq!(loop_server.join().len(), 6);

    fixture.service.close_tab("network-limit", OWNER).unwrap();
}

#[tokio::test]
async fn transport_resource_session_and_request_budgets_are_enforced() {
    // Per-resource limit (production: 32 MiB).
    let big = TestServer::spawn(1, |_, _| http_ok("text/plain", &vec![b'x'; 100]));
    let network = Network::with_limits(None, 64, 1_000, 10)
        .unwrap()
        .with_origin(Some(
            url::Url::parse(&big.endpoint)
                .unwrap()
                .origin()
                .ascii_serialization(),
        ));
    let ctx = crate::browser::local::PreviewContext::new(
        "0123456789abcdef0123456789abcdef",
        "nonce",
        true,
        true,
    );
    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&big.endpoint);
    let error = network.fetch(&encoded, &ctx).await.unwrap_err();
    assert!(error.starts_with("too_large:"), "{error}");
    big.join();

    // Session byte budget (production: 128 MiB) cancels the session on overflow.
    let small = TestServer::spawn(2, |_, _| http_ok("text/plain", &vec![b'y'; 60]));
    let network = Network::with_limits(None, 1_000, 100, 10)
        .unwrap()
        .with_origin(Some(
            url::Url::parse(&small.endpoint)
                .unwrap()
                .origin()
                .ascii_serialization(),
        ));
    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&small.endpoint);
    let first = network.fetch(&encoded, &ctx).await.unwrap();
    assert_eq!(first.0.len(), 60);
    let error = network.fetch(&encoded, &ctx).await.unwrap_err();
    assert!(error.starts_with("too_large:"), "{error}");
    assert!(error.contains("network budget"), "{error}");
    assert!(network.cancel.is_cancelled());
    let cancelled = network.fetch(&encoded, &ctx).await.unwrap_err();
    assert!(cancelled.contains("closed"), "{cancelled}");
    small.join();

    // Request count budget (production: 512 per session).
    let tiny = TestServer::spawn(2, |_, _| http_ok("text/plain", b"ok"));
    let network = Network::with_limits(None, 1_000, 10_000, 2)
        .unwrap()
        .with_origin(Some(
            url::Url::parse(&tiny.endpoint)
                .unwrap()
                .origin()
                .ascii_serialization(),
        ));
    let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&tiny.endpoint);
    assert_eq!(
        network.fetch(&encoded, &ctx).await.unwrap().0.as_slice(),
        b"ok"
    );
    assert_eq!(
        network.fetch(&encoded, &ctx).await.unwrap().0.as_slice(),
        b"ok"
    );
    let error = network.fetch(&encoded, &ctx).await.unwrap_err();
    assert!(error.contains("request budget exhausted"), "{error}");
    assert_eq!(tiny.join().len(), 2);
}

#[test]
fn no_proxy_client_explicitly_disables_implicit_environment_routing() {
    const CHILD: &str = "TAOMNI_LOCAL_HTML_NO_PROXY_CHILD_URL";
    if let Ok(target) = std::env::var(CHILD) {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let fixture = Fixture::new();
            let path = fixture.html("child.html", "<p>child</p>");
            let session = fixture.open("proxy-env-child", &path, true, true, "none", None);
            let session = grant_local(&fixture, &session, &target);
            let response = get_net(&net_url(&session, &target), OWNER).await;
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(
                response.body().as_slice(),
                b"direct despite proxy environment"
            );
            fixture.service.close_tab("proxy-env-child", OWNER).unwrap();
        });
        return;
    }
    // Set environment only for an isolated subprocess, never mutate the
    // multithreaded parent process environment (unsafe in Rust 2024).
    let server = TestServer::spawn(1, |_, _| {
        http_ok("text/plain", b"direct despite proxy environment")
    });
    let implicit = TcpListener::bind("127.0.0.1:0").unwrap();
    implicit.set_nonblocking(true).unwrap();
    let proxy = format!("http://{}", implicit.local_addr().unwrap());
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args([
            "--exact",
            "browser::local::tests::network::no_proxy_client_explicitly_disables_implicit_environment_routing",
            "--nocapture",
        ])
        .env(CHILD, &server.endpoint)
        .env("NO_PROXY", "")
        .env("no_proxy", "");
    for key in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
    ] {
        child.env(key, &proxy);
    }
    let output = child.output().unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(server.join().len(), 1);
    assert!(
        implicit.accept().is_err(),
        "No-proxy request reached the environment proxy"
    );
    let invalid = crate::proxy::AppProxyConfig {
        enabled: true,
        ..Default::default()
    };
    assert!(crate::proxy::resolve_strict_with_db(&invalid, None, None).is_err());
}

#[tokio::test]
async fn local_scope_is_exact_revocable_and_never_needed_for_site_file_access() {
    let f = Fixture::new();
    let path = f.html("grant.html", "<p>untouched</p>");
    let s = f.open("dev-scope", &path, true, true, "none", None);
    let dest = "http://127.0.0.1:7141/";
    let denied = get_net(&net_url(&s, dest), OWNER).await;
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    assert!(body_text(&denied).contains("no grant"));
    let approved = grant_local(&f, &s, dest);
    assert_ne!(s.preview.token, approved.preview.token);
    assert_eq!(
        approved.preview.development_origin.as_deref(),
        Some("http://127.0.0.1:7141")
    );
    assert_eq!(
        get_net(&net_url(&s, dest), OWNER).await.status(),
        StatusCode::FORBIDDEN
    );
    for other in ["http://127.0.0.1:7142/", "http://localhost:7141/"] {
        assert!(body_text(&get_net(&net_url(&approved, other), OWNER).await).contains("no grant"));
    }
    assert!(
        f.service
            .set_development_origin("wrong", "dev-scope", &approved.preview.token, None)
            .is_err()
    );
    let revoked = f
        .service
        .set_development_origin(OWNER, "dev-scope", &approved.preview.token, None)
        .unwrap();
    assert!(revoked.preview.development_origin.is_none());
    assert!(body_text(&get_net(&net_url(&revoked, dest), OWNER).await).contains("no grant"));
    assert!(
        f.service
            .set_development_origin(OWNER, "dev-scope", &s.preview.token, Some(dest))
            .is_err()
    );
    assert_eq!(
        super::get(&revoked.preview.url, OWNER).status(),
        StatusCode::OK
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "<p>untouched</p>");
}
