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
