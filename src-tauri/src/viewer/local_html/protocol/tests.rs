use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

#[derive(Default)]
struct Offline {
    reads: AtomicUsize,
}

impl LiveSession for Offline {
    fn token(&self) -> &str {
        TOKEN
    }

    fn owner_window(&self) -> &str {
        "main"
    }

    fn profile_generation(&self) -> &str {
        "first"
    }
}

impl ResourceSession for Offline {
    fn read(&self, relative: &str) -> Result<PreparedResource, String> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        if relative != "index.html" {
            return Err("not_found: private fixture detail".into());
        }
        Ok(PreparedResource {
            bytes: b"<p>private fixture content</p><script>author()</script>".to_vec(),
            mime: "text/html".into(),
            context: PreviewContext::new(TOKEN, "test-nonce", false, false),
        })
    }
}

fn request(path: &str) -> Request<Vec<u8>> {
    Request::builder()
        .uri(format!("taomni-preview://localhost/{TOKEN}/{path}"))
        .body(Vec::new())
        .unwrap()
}

#[tokio::test]
async fn offline_provider_has_no_network_and_never_reads_for_a_foreign_owner() {
    let session = Arc::new(Offline::default());
    let lookup = |_: &str| Some(session.clone());
    for (path, owner) in [
        ("_net/encoded", Some("main".into())),
        ("index.html", Some("other".into())),
        ("index.html", None),
    ] {
        let response = serve_async(request(path), owner, lookup).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(response.headers()["Cache-Control"], "no-store");
    }
    assert_eq!(session.reads.load(Ordering::SeqCst), 0);
    let response = serve_async(request("index.html"), Some("main".into()), lookup).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["Referrer-Policy"], "no-referrer");
    assert_eq!(response.headers()["Access-Control-Allow-Origin"], "null");
    let policy = response.headers()["Content-Security-Policy"]
        .to_str()
        .unwrap();
    assert!(policy.contains("script-src 'nonce-test-nonce'"));
    let body = std::str::from_utf8(response.body()).unwrap();
    assert!(body.contains("private fixture content"));
    assert!(body.contains("taomni-html-preview"));
    assert!(!body.contains("author()"));
    assert_eq!(session.reads.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn post_read_recheck_discards_bytes_and_errors_after_revocation_or_replacement() {
    for path in ["index.html", "missing.css"] {
        for replacement in [None, Some(Arc::new(Offline::default()))] {
            let session = Arc::new(Offline::default());
            // Deterministically change the live lookup as soon as disk work
            // has run. Even an identical token and owner cannot authorize a
            // result from a different session allocation.
            let lookup = |_: &str| {
                if session.reads.load(Ordering::SeqCst) == 0 {
                    Some(session.clone())
                } else {
                    replacement.clone()
                }
            };
            let response = serve_async(request(path), Some("main".into()), lookup).await;
            assert_eq!(session.reads.load(Ordering::SeqCst), 1);
            assert_eq!(response.status(), StatusCode::FORBIDDEN);
            assert_eq!(
                response.body(),
                b"permission: Preview authorization expired"
            );
        }
    }
}

#[tokio::test]
async fn production_dispatch_keeps_offline_resources_and_denials_out_of_the_legacy_adapter() {
    use crate::viewer::local_html::{
        LocalSource,
        owner::{Opened, Owner, Selection},
    };
    fn unexpected_legacy_lookup(_: &str) -> Option<Arc<Offline>> {
        panic!("a live offline document must never reach the legacy adapter");
    }
    let owner = Owner::for_profile("dispatch-profile");
    let lease = owner.attach("main").unwrap();
    let directory = tempfile::tempdir().unwrap();
    let html = directory.path().join("index.html");
    std::fs::write(&html, "<p>Core-only</p><script>denied()</script>").unwrap();
    let grant = owner
        .grant(
            &lease,
            Selection {
                path: html.to_str().unwrap(),
                source: LocalSource::Local,
                read_only_reason: None,
                request_id: "dispatch",
                expected_file: None,
            },
        )
        .unwrap();
    let Opened::Opened { preview } = owner.open(&lease, &grant.grant_id, "dispatch").unwrap()
    else {
        panic!("expected a new document");
    };
    let req = |path: &str| {
        Request::builder()
            .uri(format!(
                "taomni-preview://localhost/{}/{path}",
                preview.token
            ))
            .body(Vec::new())
            .unwrap()
    };
    let response = dispatch(
        req("index.html"),
        Some("main".into()),
        unexpected_legacy_lookup,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let body = std::str::from_utf8(response.body()).unwrap();
    assert!(body.contains("Core-only") && !body.contains("denied()"));
    for (path, window) in [
        ("index.html", "other"),
        ("_net/encoded", "main"),
        ("forbidden.css", "main"),
    ] {
        let response = dispatch(req(path), Some(window.into()), unexpected_legacy_lookup).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert!(!String::from_utf8_lossy(response.body()).contains("Core-only"));
    }
    owner.set_locked(true);
    let revoked = dispatch(req("index.html"), Some("main".into()), |_| {
        None::<Arc<Offline>>
    })
    .await;
    assert_eq!(revoked.status(), StatusCode::FORBIDDEN);

    let legacy = dispatch(request("index.html"), Some("main".into()), |key| {
        (key == TOKEN).then(|| {
            static LEGACY: std::sync::LazyLock<Arc<Offline>> =
                std::sync::LazyLock::new(Default::default);
            LEGACY.clone()
        })
    })
    .await;
    assert_eq!(legacy.status(), StatusCode::OK);
    assert!(String::from_utf8_lossy(legacy.body()).contains("private fixture content"));
}
