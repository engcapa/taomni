use super::*;
use crate::viewer::local_html::{access::GrantRequest, protocol::serve_async, service::Registry};
use std::{fs, time::Duration};
use tauri::http::{Request, Response, StatusCode};

type Offline = Document;

async fn get(registry: &Registry<Offline>, url: &str, owner: &str) -> Response<Vec<u8>> {
    let request = Request::builder().uri(url).body(Vec::new()).unwrap();
    serve_async(request, Some(owner.to_owned()), |token| {
        registry.lookup(token)
    })
    .await
}

fn request(path: &str) -> GrantRequest<'_> {
    GrantRequest {
        path,
        source: "workspace",
        owner_window: "main",
        profile_generation: "profile",
        read_only_reason: None,
        request_id: Some("request"),
        expected_file: None,
    }
}

#[tokio::test]
async fn offline_document_opens_real_files_refreshes_and_closes_without_a_browser_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("local file.htm");
    fs::write(
        &path,
        "<link href='local.css' rel='stylesheet'><p>first</p><script>author()</script>",
    )
    .unwrap();
    fs::write(dir.path().join("local.css"), "p{color:green}").unwrap();
    fs::write(dir.path().join("secret.css"), "unrelated").unwrap();

    let registry = Arc::new(Registry::<Offline>::default());
    let scope = registry.scope();
    let receipt = scope
        .authorize(request(path.to_str().unwrap()), Duration::from_secs(60))
        .unwrap();
    assert!(scope.peek_grant(&receipt.grant_id, "detached").is_err());
    let grant = scope.consume_grant(&receipt.grant_id, "main").unwrap();
    assert!(scope.peek_grant(&receipt.grant_id, "main").is_err());
    let verified = grant.revalidate("main").unwrap();
    let first = {
        let mut profile = scope.active().unwrap();
        let first = Arc::new(
            profile
                .open_document(
                    "doc",
                    verified,
                    crate::viewer::local_html::owner::Permissions::OFFLINE,
                )
                .unwrap(),
        );
        assert!(profile.install("doc", first.clone()).is_none());
        first
    };
    let url = first.url();
    assert!(url.ends_with("/local%20file.htm"));
    let base = url.rsplit_once('/').unwrap().0;
    assert_eq!(
        get(&registry, &url, "other").await.status(),
        StatusCode::FORBIDDEN
    );
    let response = get(&registry, &url, "main").await;
    assert_eq!(response.status(), StatusCode::OK);
    let text = std::str::from_utf8(response.body()).unwrap();
    assert!(text.contains("first"));
    assert!(!text.contains("author()"));
    assert_eq!(
        get(&registry, &format!("{base}/local.css"), "main")
            .await
            .body(),
        b"p{color:green}"
    );
    for path in ["secret.css", "_net/encoded"] {
        assert_eq!(
            get(&registry, &format!("{base}/{path}"), "main")
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
    }

    fs::write(
        &path,
        "<p>second saved version</p><script>author()</script>",
    )
    .unwrap();
    let next = scope
        .prepare_reload("doc", "main")
        .unwrap()
        .commit(true, std::convert::identity)
        .unwrap();
    assert!(Arc::ptr_eq(&registry.lookup(&next.token).unwrap(), &next));
    assert_ne!(first.token, next.token);
    assert_ne!(first.nonce, next.nonce);
    assert!(next.document_generation > first.document_generation);
    assert_eq!(
        get(&registry, &url, "main").await.status(),
        StatusCode::FORBIDDEN
    );
    let response = get(&registry, &next.url(), "main").await;
    let text = std::str::from_utf8(response.body()).unwrap();
    assert!(text.contains("second saved version"));
    assert!(text.contains("author()"));
    let base = next.url();
    let base = base.rsplit_once('/').unwrap().0;
    for path in ["local.css", "_net/encoded"] {
        assert_eq!(
            get(&registry, &format!("{base}/{path}"), "main")
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
    }
    assert!(scope.close_document("doc", "other").is_err());
    assert_eq!(
        get(&registry, &next.url(), "main").await.status(),
        StatusCode::OK
    );
    scope.close_document("doc", "main").unwrap();
    assert_eq!(
        get(&registry, &next.url(), "main").await.status(),
        StatusCode::FORBIDDEN
    );
}

#[test]
fn core_grants_do_not_expand_plugin_scope_or_silently_accept_a_changed_module_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.html");
    fs::write(&path, "<p>local</p>").unwrap();
    let path = path.to_str().unwrap();
    let registry = Arc::new(Registry::<Offline>::default());
    let scope = registry.scope();
    let mut plugin = request(path);
    plugin.owner_window = "plugin-mail";
    assert_eq!(
        scope
            .authorize(plugin, Duration::from_secs(60))
            .unwrap_err()
            .detail,
        "attachment-handoff-only"
    );
    let mut changed = request(path);
    changed.expected_file = Some("stale");
    assert_eq!(
        scope
            .authorize(changed, Duration::from_secs(60))
            .unwrap_err()
            .detail,
        "module-file-changed"
    );
    assert_eq!(scope.active().unwrap().grants.len(), 0);
}

fn install(scope: &Scope<Offline>, path: &str, id: &str) -> Arc<Offline> {
    let receipt = scope
        .authorize(request(path), Duration::from_secs(60))
        .unwrap();
    let grant = scope
        .consume_grant(&receipt.grant_id, "main")
        .unwrap()
        .revalidate("main")
        .unwrap();
    let mut profile = scope.active().unwrap();
    let current = Arc::new(
        profile
            .open_document(
                id,
                grant,
                crate::viewer::local_html::owner::Permissions::OFFLINE,
            )
            .unwrap(),
    );
    assert!(profile.install(id, current.clone()).is_none());
    current
}

#[test]
fn stale_reload_cannot_replace_a_reopened_tab_or_a_reused_window() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.html");
    fs::write(&path, "first").unwrap();
    let registry = Arc::new(Registry::<Offline>::default());
    let scope = registry.scope();
    let path = path.to_str().unwrap();
    for event in ["tab", "window", "profile"] {
        let original = install(&scope, path, "doc");
        let late = scope.prepare_reload("doc", "main").unwrap();
        match event {
            "tab" => scope.close_document("doc", "main").unwrap(),
            "window" => assert_eq!(scope.close_window("main"), 1),
            _ => assert_eq!(scope.invalidate_all(), 1),
        }
        let fresh = install(&scope, path, "doc");
        let result = late.commit(true, |_| panic!("stale reload reached publication"));
        assert!(matches!(result, Err(e) if e.detail == "tab-generation"));
        assert!(registry.lookup(&original.token).is_none());
        assert!(Arc::ptr_eq(&registry.lookup(&fresh.token).unwrap(), &fresh));
        assert!(!fresh.allow_scripts);
        scope.close_document("doc", "main").unwrap();
    }
}

#[test]
fn first_committed_reload_wins_and_unrelated_documents_do_not_conflict() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.html");
    fs::write(&path, "active").unwrap();
    let registry = Arc::new(Registry::<Offline>::default());
    let scope = registry.scope();
    let path = path.to_str().unwrap();
    let original = install(&scope, path, "doc");
    let slow = scope.prepare_reload("doc", "main").unwrap();
    let next = scope.prepare_reload("doc", "main").unwrap();
    let other = install(&scope, path, "other");
    let fresh = next.commit(false, std::convert::identity).unwrap();
    assert!(fresh.document_generation > other.document_generation);
    let result = slow.commit(true, std::convert::identity);
    assert!(matches!(result, Err(e) if e.detail == "tab-generation"));
    assert!(registry.lookup(&original.token).is_none());
    assert!(Arc::ptr_eq(&registry.lookup(&other.token).unwrap(), &other));
    assert!(Arc::ptr_eq(&registry.lookup(&fresh.token).unwrap(), &fresh));
    assert!(!fresh.allow_scripts);
}

#[test]
fn revoked_reload_never_republishes_a_token_or_opens_an_empty_slot() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.html");
    fs::write(&path, "active").unwrap();
    let registry = Arc::new(Registry::<Offline>::default());
    let scope = registry.scope();
    let original = install(&scope, path.to_str().unwrap(), "doc");
    let pending = scope.prepare_reload("doc", "main").unwrap();
    scope.revoke_source(LocalSource::Workspace);
    let result = pending.commit(true, std::convert::identity);
    assert!(matches!(result, Err(e) if e.detail == "tab-unknown"));
    assert_eq!(scope.active().unwrap().sessions.len(), 0);
    assert!(registry.lookup(&original.token).is_none());
}

#[test]
fn abandoning_a_prepared_reload_leaves_the_current_document_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.html");
    fs::write(&path, "active").unwrap();
    let registry = Arc::new(Registry::<Offline>::default());
    let scope = registry.scope();
    let original = install(&scope, path.to_str().unwrap(), "doc");
    drop(scope.prepare_reload("doc", "main").unwrap());
    assert!(Arc::ptr_eq(
        &registry.lookup(&original.token).unwrap(),
        &original
    ));
    let fresh = scope
        .prepare_reload("doc", "main")
        .unwrap()
        .commit(false, std::convert::identity)
        .unwrap();
    assert_eq!(fresh.document_generation, original.document_generation + 1);
}
