use super::*;
use crate::viewer::local_html::{access::GrantRequest, protocol::serve_async, service::Registry};
use std::{fs, time::Duration};
use tauri::http::{Request, Response, StatusCode};

type Offline = Document<()>;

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
    let grant = scope
        .consume_grant::<()>(&receipt.grant_id, "main")
        .unwrap();
    assert!(scope.peek_grant(&receipt.grant_id, "main").is_err());
    let verified = grant.revalidate("main").unwrap();
    let first = {
        let mut profile = scope.active().unwrap();
        let first = Arc::new(profile.open_document("doc", verified, None, false).unwrap());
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
    let next = {
        let mut profile = scope.active().unwrap();
        let next = Arc::new(
            first
                .reload(profile.sessions.next_generation(), true)
                .unwrap(),
        );
        assert!(Arc::ptr_eq(
            &profile.install("doc", next.clone()).unwrap(),
            &first
        ));
        next
    };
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
