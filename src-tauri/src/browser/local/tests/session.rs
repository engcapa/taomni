//! Tab session lifecycle: open/reload/set_network, ownership, limits and cleanup.
use super::{
    Fixture, GENERATION, OTHER_OWNER, OWNER, TestServer, get, http_ok, net_url, token_prefix,
};
use crate::browser::local::protocol;
use crate::browser::model::{ErrorCode, LOCAL_HTML_LIMIT};
use crate::proxy::AppProxyConfig;
use std::collections::HashSet;
use std::fs;
use tauri::http::StatusCode;

fn net_request(url: &str) -> tauri::http::Request<Vec<u8>> {
    tauri::http::Request::builder()
        .uri(url)
        .body(Vec::new())
        .unwrap()
}

async fn net_get(url: &str, owner: &str) -> tauri::http::Response<Vec<u8>> {
    protocol::serve_async(net_request(url), Some(owner.to_string())).await
}

#[test]
fn open_exposes_preview_projection_and_uses_rotating_tokens() {
    let fixture = Fixture::new();
    let path = fixture.html("app.html", "<h1>v1</h1><script>window.author=1</script>");
    let opened = fixture.open_local("tab-1", &path);
    assert_eq!(opened.tab_id, "tab-1");
    assert_eq!(opened.name, "app.html");
    assert_eq!(opened.source, "local");
    assert_eq!(opened.allow_scripts, true);
    assert_eq!(opened.allow_network, false);
    assert_eq!(opened.proxy_mode, "app");
    assert_eq!(opened.document_generation, 1);
    assert_eq!(opened.preview.allow_network, false);
    assert_eq!(opened.preview.proxy_mode, "app");
    assert_eq!(opened.preview.token.len(), 32);
    assert!(
        opened
            .preview
            .token
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    );
    assert!(opened.preview.url.ends_with("/app.html"));
    assert!(opened.preview.url.contains(&opened.preview.token));

    let snapshot = opened.tab_snapshot();
    assert!(!snapshot.needs_open);
    assert_eq!(snapshot.path, opened.path);
    assert_eq!(snapshot.name, opened.name);
    assert_eq!(snapshot.allow_scripts, true);
    assert_eq!(snapshot.allow_network, false);
    assert_eq!(snapshot.document_generation, 1);
    assert_eq!(snapshot.source, "local");
    assert_eq!(snapshot.proxy_mode.as_deref(), Some("app"));
    assert_eq!(snapshot.preview.as_ref().unwrap().url, opened.preview.url);
    assert_eq!(
        snapshot.preview.as_ref().unwrap().token,
        opened.preview.token
    );

    let response = get(&opened.preview.url, OWNER);
    assert_eq!(response.status(), StatusCode::OK);
    let body = super::body_text(&response);
    assert!(body.contains("window.author=1"));
    assert!(body.contains("taomni-html-preview"));
    let csp = response.headers()["Content-Security-Policy"]
        .to_str()
        .unwrap();
    assert!(csp.contains("'unsafe-inline'"));
    assert!(csp.contains("sandbox allow-scripts"));
}

#[test]
fn reload_refreshes_token_generation_and_script_policy() {
    let fixture = Fixture::new();
    let path = fixture.html("app.html", "<h1>v1</h1><script>window.author=1</script>");
    let opened = fixture.open_local("tab-1", &path);
    let old_url = opened.preview.url.clone();

    // The saved version changes on disk; reload re-reads it and turns scripts off.
    fs::write(
        &path,
        b"<!doctype html><html><body><h1>v2 saved</h1><script>window.author=2</script></body></html>",
    )
    .unwrap();
    let reloaded = fixture
        .service
        .reload("tab-1", OWNER, false, false, "app", None)
        .unwrap();
    assert_eq!(reloaded.document_generation, 2);
    assert_ne!(reloaded.preview.token, opened.preview.token);
    assert_ne!(reloaded.preview.url, old_url);
    assert_eq!(reloaded.allow_scripts, false);
    assert_eq!(get(&old_url, OWNER).status(), StatusCode::FORBIDDEN);

    let response = get(&reloaded.preview.url, OWNER);
    assert_eq!(response.status(), StatusCode::OK);
    let body = super::body_text(&response);
    assert!(body.contains("v2 saved"));
    assert!(!body.contains("window.author"));
    assert!(body.contains("taomni-html-preview"));
    let csp = response.headers()["Content-Security-Policy"]
        .to_str()
        .unwrap();
    let script_src = csp
        .split(';')
        .find(|directive| directive.trim_start().starts_with("script-src"))
        .unwrap();
    assert!(script_src.contains("'nonce-"), "{script_src}");
    assert!(!script_src.contains("unsafe-inline"), "{script_src}");
    // New identity is adopted so subsequent entry loads keep working.
    assert_eq!(get(&reloaded.preview.url, OWNER).status(), StatusCode::OK);
}

#[test]
fn reload_revalidates_missing_symlink_and_oversized_entries() {
    let fixture = Fixture::new();
    let path = fixture.html("app.html", "<p>present</p>");
    fixture.open_local("tab", &path);
    fs::remove_file(&path).unwrap();
    let error = fixture
        .service
        .reload("tab", OWNER, false, true, "app", None)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert_eq!(error.detail_id.as_deref(), Some("missing"));

    // Oversized entry is rejected on reload as well.
    let path = fixture.html("large.html", "<p>small</p>");
    fixture.open_local("tab-large", &path);
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(LOCAL_HTML_LIMIT + 1)
        .unwrap();
    let error = fixture
        .service
        .reload("tab-large", OWNER, false, true, "app", None)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::TooLarge);
    assert_eq!(error.detail_id.as_deref(), Some("html-too-large"));
}

#[cfg(unix)]
#[test]
fn reload_rejects_symlink_swap_and_wrong_owner_or_unknown_tab() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new();
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.html");
    fs::write(&secret, b"<p>outside secret</p>").unwrap();
    let path = fixture.html("app.html", "<p>local</p>");
    fixture.open_local("tab", &path);

    let error = fixture
        .service
        .reload("tab", OTHER_OWNER, false, true, "app", None)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::StaleOwner);
    assert_eq!(error.detail_id.as_deref(), Some("tab-owner"));
    let error = fixture
        .service
        .reload("missing-tab", OWNER, false, true, "app", None)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::StaleOwner);
    assert_eq!(error.detail_id.as_deref(), Some("tab-unknown"));

    fs::remove_file(&path).unwrap();
    symlink(&secret, &path).unwrap();
    let error = fixture
        .service
        .reload("tab", OWNER, false, true, "app", None)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PolicyDenied);
    assert_eq!(error.detail_id.as_deref(), Some("symlink"));
}

#[tokio::test]
async fn set_network_rotates_tokens_cancels_old_transport_and_preserves_scripts() {
    let server = TestServer::spawn(1, |_, _| http_ok("text/plain", b"networked"));
    let fixture = Fixture::new();
    let path = fixture.html("app.html", "<h1><script>window.author=1</script></h1>");
    let opened = fixture.open("tab", &path, false, false, "app", None);
    let offline_url = opened.preview.url.clone();
    // Without opt-in the transport URL is refused outright.
    assert_eq!(get(&offline_url, OWNER).status(), StatusCode::OK);
    assert!(!super::body_text(&get(&offline_url, OWNER)).contains("window.author"));
    let blocked = net_get(&net_url(&opened, &server.endpoint), OWNER).await;
    assert_eq!(blocked.status(), StatusCode::FORBIDDEN);
    assert!(super::body_text(&blocked).contains("Network is disabled"));

    // Enabling network rotates token and generation while scripts stay off.
    let online = fixture
        .service
        .set_network("tab", OWNER, true, "none", None)
        .unwrap();
    assert_eq!(online.document_generation, 2);
    assert_ne!(online.preview.token, opened.preview.token);
    assert!(online.allow_network);
    assert!(!online.allow_scripts);
    assert_eq!(get(&offline_url, OWNER).status(), StatusCode::FORBIDDEN);
    let entry_csp = get(
        &format!("{}/app.html", token_prefix(&online.preview.url)),
        OWNER,
    );
    assert_eq!(entry_csp.status(), StatusCode::OK);
    assert!(
        entry_csp.headers()["Content-Security-Policy"]
            .to_str()
            .unwrap()
            .contains("script-src 'nonce-")
    );
    assert!(!super::body_text(&entry_csp).contains("window.author"));
    // Opting in to Internet access cannot authorize a local development service.
    let denied = net_get(&net_url(&online, &server.endpoint), OWNER).await;
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    assert!(super::body_text(&denied).contains("no grant"));
    let authorized = fixture.grant_local(&online, &server.endpoint);
    assert_eq!(
        authorized.document_generation,
        online.document_generation + 1
    );
    assert_ne!(authorized.preview.token, online.preview.token);
    assert!(!authorized.allow_scripts);
    assert_eq!(
        get(&online.preview.url, OWNER).status(),
        StatusCode::FORBIDDEN
    );
    let fetched = net_get(&net_url(&authorized, &server.endpoint), OWNER).await;
    assert_eq!(fetched.status(), StatusCode::OK);
    assert_eq!(fetched.body().as_slice(), b"networked");

    // Revoking network immediately invalidates the online token and transport.
    let revoked = fixture
        .service
        .set_network("tab", OWNER, false, "none", None)
        .unwrap();
    assert_eq!(
        revoked.document_generation,
        authorized.document_generation + 1
    );
    assert_ne!(revoked.preview.token, authorized.preview.token);
    assert!(revoked.preview.development_origin.is_none());
    assert!(!revoked.allow_network);
    assert_eq!(
        get(
            &format!("{}/app.html", token_prefix(&revoked.preview.url)),
            OWNER
        )
        .status(),
        StatusCode::OK
    );
    let online_entry = format!("{}/app.html", token_prefix(&authorized.preview.url));
    assert_eq!(
        get(&online_entry, OTHER_OWNER).status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(get(&online_entry, OWNER).status(), StatusCode::FORBIDDEN);
    let blocked_again = net_get(&net_url(&authorized, &server.endpoint), OWNER).await;
    assert_eq!(blocked_again.status(), StatusCode::FORBIDDEN);
    let offline_old = net_get(&net_url(&opened, &server.endpoint), OWNER).await;
    assert_eq!(offline_old.status(), StatusCode::FORBIDDEN);
    assert_eq!(server.join().len(), 1);

    // Wrong owner and unknown tabs cannot toggle another window's preview.
    let error = fixture
        .service
        .set_network("tab", OTHER_OWNER, true, "none", None)
        .unwrap_err();
    assert_eq!(error.detail_id.as_deref(), Some("tab-owner"));
    let error = fixture
        .service
        .set_network("missing", OWNER, true, "none", None)
        .unwrap_err();
    assert_eq!(error.detail_id.as_deref(), Some("tab-unknown"));
    let error = fixture
        .service
        .set_network("tab", OWNER, true, "bogus", None)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyFailed);
    assert_eq!(error.detail_id.as_deref(), Some("proxy-mode"));
}

#[tokio::test]
async fn reopening_an_existing_tab_replaces_its_session_and_generation() {
    let fixture = Fixture::new();
    let path = fixture.html("restore.html", "<p>restore me</p>");
    let first = fixture.open_local("restored-tab", &path);
    let first_url = first.preview.url.clone();
    assert_eq!(first.document_generation, 1);

    // Restored tabs are re-authorised by Core with their existing tab id.
    let reopened = fixture.open_local("restored-tab", &path);
    assert_eq!(reopened.document_generation, 2);
    assert_ne!(reopened.preview.token, first.preview.token);
    assert_eq!(get(&first_url, OWNER).status(), StatusCode::FORBIDDEN);
    assert_eq!(get(&reopened.preview.url, OWNER).status(), StatusCode::OK);
    assert_eq!(fixture.service.active_tabs(), 1);
}

#[test]
fn close_tab_and_window_release_only_their_owner() {
    let fixture = Fixture::new();
    let path = fixture.html("index.html", "<p>close</p>");
    let tab = fixture.open_local("tab-1", &path);
    let other = fixture.open_as(
        "tab-2",
        &path,
        OTHER_OWNER,
        GENERATION,
        "local",
        false,
        true,
        "app",
        None,
    );
    assert_eq!(tab.tab_id, "tab-1");

    let error = fixture.service.close_tab("tab-1", OTHER_OWNER).unwrap_err();
    assert_eq!(error.code, ErrorCode::StaleOwner);
    assert_eq!(error.detail_id.as_deref(), Some("tab-owner"));
    assert_eq!(get(&tab.preview.url, OWNER).status(), StatusCode::OK);

    fixture.service.close_tab("tab-1", OWNER).unwrap();
    assert_eq!(get(&tab.preview.url, OWNER).status(), StatusCode::FORBIDDEN);
    // Closing an already closed tab is idempotent.
    fixture.service.close_tab("tab-1", OWNER).unwrap();
    assert_eq!(
        get(&other.preview.url, OTHER_OWNER).status(),
        StatusCode::OK
    );

    // Pending grants and sessions are both released when a window goes away.
    let pending = fixture.grant(&path, "local", "win-a", GENERATION);
    let grant_a = fixture.grant(&path, "local", "win-a", GENERATION);
    let consumed = fixture
        .service
        .consume_grant(&grant_a.grant_id, "win-a")
        .unwrap();
    let opened_a = fixture
        .service
        .open("win-a-tab", "win-a", consumed, false, true, "app", None)
        .unwrap();
    let grant_b = fixture.grant(&path, "local", "win-b", GENERATION);
    let consumed = fixture
        .service
        .consume_grant(&grant_b.grant_id, "win-b")
        .unwrap();
    let opened_b = fixture
        .service
        .open("win-b-tab", "win-b", consumed, false, true, "app", None)
        .unwrap();
    let released = fixture.service.close_window("win-a");
    assert_eq!(released, 2, "one pending grant and one live session");
    assert_eq!(
        get(&opened_a.preview.url, "win-a").status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(get(&opened_b.preview.url, "win-b").status(), StatusCode::OK);
    assert_eq!(
        fixture
            .service
            .peek_grant(&pending.grant_id, "win-a")
            .unwrap_err()
            .detail_id
            .as_deref(),
        Some("grant-unknown")
    );
    assert_eq!(fixture.service.close_window("no-such-window"), 0);
}

#[test]
fn invalidate_all_and_vault_lock_revoke_sessions_grants_and_old_generations() {
    let fixture = Fixture::new();
    let path = fixture.html("index.html", "<p>invalidate</p>");
    let first = fixture.open_local("tab-1", &path);
    let second = fixture.open_local("tab-2", &path);
    let pending = fixture.grant(&path, "local", OWNER, GENERATION);
    let released = fixture.service.invalidate_all();
    assert_eq!(released, 3);
    assert_eq!(fixture.service.active_tabs(), 0);
    assert_eq!(
        get(&first.preview.url, OWNER).status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        get(&second.preview.url, OWNER).status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        fixture
            .service
            .consume_grant(&pending.grant_id, OWNER)
            .unwrap_err()
            .detail_id
            .as_deref(),
        Some("grant-unknown")
    );
    let error = fixture
        .service
        .reload("tab-1", OWNER, false, true, "app", None)
        .unwrap_err();
    assert_eq!(error.detail_id.as_deref(), Some("tab-unknown"));

    // Re-authorising the same tab starts a fresh generation while old tokens
    // stay dead.
    let reopened = fixture.open_local("tab-1", &path);
    assert!(reopened.document_generation > second.document_generation);
    assert_eq!(
        get(&first.preview.url, OWNER).status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(get(&reopened.preview.url, OWNER).status(), StatusCode::OK);

    // Vault lock revokes credential-backed preview transport generations.
    assert_eq!(fixture.service.on_vault_locked(), 1);
    assert_eq!(
        get(&reopened.preview.url, OWNER).status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(fixture.service.active_tabs(), 0);
    fixture.service.clear_all();
    fixture.service.prepare_exit();
    fixture.service.shutdown();
}

#[test]
fn tab_id_and_proxy_mode_are_validated() {
    let fixture = Fixture::new();
    let path = fixture.html("index.html", "<p>validate</p>");
    let grant = fixture.grant(&path, "local", OWNER, GENERATION);
    let consumed = fixture
        .service
        .consume_grant(&grant.grant_id, OWNER)
        .unwrap();
    let error = fixture
        .service
        .open("", OWNER, consumed, false, true, "app", None)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PolicyDenied);
    assert_eq!(error.detail_id.as_deref(), Some("invalid-tab"));

    let grant = fixture.grant(&path, "local", OWNER, GENERATION);
    let consumed = fixture
        .service
        .consume_grant(&grant.grant_id, OWNER)
        .unwrap();
    let error = fixture
        .service
        .open("tab", OWNER, consumed, true, true, "bogus", None)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyFailed);
    assert_eq!(error.detail_id.as_deref(), Some("proxy-mode"));
}

#[test]
fn max_256_active_previews_per_profile() {
    let fixture = Fixture::new();
    let path = fixture.html("index.html", "<p>many</p>");
    let mut tokens = HashSet::new();
    let mut generations = HashSet::new();
    let mut urls = Vec::new();
    for index in 0..crate::browser::model::MAX_LOCAL_PREVIEWS {
        let opened = fixture.open_local(&format!("tab-{index}"), &path);
        assert!(tokens.insert(opened.preview.token.clone()));
        assert!(generations.insert(opened.document_generation));
        urls.push(opened.preview.url.clone());
    }
    assert_eq!(fixture.service.active_tabs(), 256);
    assert_eq!(get(&urls[0], OWNER).status(), StatusCode::OK);

    let grant = fixture.grant(&path, "local", OWNER, GENERATION);
    let consumed = fixture
        .service
        .consume_grant(&grant.grant_id, OWNER)
        .unwrap();
    let error = fixture
        .service
        .open("tab-overflow", OWNER, consumed, false, true, "app", None)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::TooLarge);
    assert_eq!(error.detail_id.as_deref(), Some("too-many-previews"));
    assert!(error.retryable);
    assert_eq!(fixture.service.active_tabs(), 256);

    // Closing one preview frees a slot for the next one.
    fixture.service.close_tab("tab-0", OWNER).unwrap();
    assert_eq!(get(&urls[0], OWNER).status(), StatusCode::FORBIDDEN);
    let reopened = fixture.open_local("tab-overflow", &path);
    assert_eq!(fixture.service.active_tabs(), 256);
    assert_eq!(get(&reopened.preview.url, OWNER).status(), StatusCode::OK);
}

#[test]
fn local_caps_and_proxy_resolution_helpers_are_consistent() {
    let directory = tempfile::tempdir().unwrap();
    let caps = crate::browser::local::local_caps();
    assert!(caps.isolated);
    assert_eq!(caps.routes, vec!["app", "custom", "none"]);
    assert!(!caps.persistent_sites);
    assert_eq!(caps.engine, "local-preview");
    assert!(caps.limitations.is_empty());

    let app_proxy = directory.path().join("proxy.json");
    let direct = crate::browser::local::resolve_local_proxy(
        "none",
        &AppProxyConfig::default(),
        &app_proxy,
        None,
        None,
    )
    .unwrap();
    assert!(direct.is_direct());
    let error = crate::browser::local::resolve_local_proxy(
        "bogus",
        &AppProxyConfig::default(),
        &app_proxy,
        None,
        None,
    )
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyFailed);
    let error = crate::browser::local::resolve_local_proxy(
        "custom",
        &AppProxyConfig::default(),
        &app_proxy,
        None,
        None,
    )
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyFailed);
}
