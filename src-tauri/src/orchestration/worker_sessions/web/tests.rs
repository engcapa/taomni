use super::*;
use crate::orchestration::worker_sessions::companion::Companion;

pub(in crate::orchestration::worker_sessions) fn projection(review: &str) -> Projection {
    Projection::Web(Snapshot {
        version: VERSION.into(),
        review: review.into(),
        page_id: "rust-slices".into(),
        bytes: 512,
        sha256: "a".repeat(64),
        limited: false,
        headings: vec![
            Heading {
                level: 1,
                text: "The Slice Type".into(),
            },
            Heading {
                level: 2,
                text: "Sample public heading".into(),
            },
        ],
    })
}

pub(in crate::orchestration::worker_sessions) async fn offline(review: Arc<Review>) -> Projection {
    let stop = CancellationToken::new();
    companion::prepare(review.clone(), stop.clone())
        .await
        .unwrap();
    let html=br#"<main><h1>The Slice Type</h1><h2>Approved heading</h2><h2 hidden>Private heading</h2>
        <script>document.title="sensitive"</script><iframe src="https://unselected.invalid/"></iframe></main>"#;
    parse(&review, stop, html).await.unwrap()
}

#[test]
fn r376_public_pages_use_fixed_https_paths_and_no_caller_selected_origin() {
    let catalog = pages().unwrap();
    assert_eq!(catalog.len(), 3);
    for page in catalog {
        assert!(page.url.starts_with("https://doc.rust-lang.org/book/ch04-"));
        assert!(select(&page.id).unwrap() == page);
    }
    for name in [
        "https://doc.rust-lang.org/book/ch04-03-slices.html",
        "/book",
        "rust-slices?token=example",
        "rust-slices ",
        "RUST-SLICES",
        "rust-slices/../rust-ownership",
    ] {
        assert!(select(name).is_err());
    }
}

#[test]
fn r376_response_verifies_the_original_digest_version_page_and_all_heading_fields() {
    let _pairing = super::super::chat::tests::Pairing::isolated();
    let dir =
        crate::orchestration::store::snapshot::temporary(&std::env::temp_dir(), "doc-headers-")
            .unwrap();
    let owner = OrchestrationService::open_persistent(dir.path(), "g").unwrap();
    let input = Input {
        page: select("rust-slices").unwrap(),
        route: Choice::Direct.download(&owner).unwrap(),
        companion: Companion::capture().unwrap(),
        vault: owner.vault_epoch(),
        binding: "b".repeat(64),
    };
    let sha = "a".repeat(64);
    let good = json!({"version":VERSION,"review":"original","pageId":"rust-slices","sha256":sha,"bytes":34,"limited":false,
        "headings":[{"level":1,"text":"The Slice Type"},{"level":3,"text":"Example"}]});
    let read = |v: &Value| {
        decode(
            &input,
            "original",
            34,
            &sha,
            &serde_json::to_vec(v).unwrap(),
        )
    };
    assert!(read(&good).is_ok());
    for (key, value) in [
        ("version", json!("changed")),
        ("review", json!("different")),
        ("pageId", json!("rust-ownership")),
        ("sha256", json!("b".repeat(64))),
        ("bytes", json!(36)),
        ("limited", json!(true)),
        ("body", json!("must not be disclosed")),
        ("headings", json!([])),
        ("headings", json!([{"level":1,"text":"Title changed"}])),
        (
            "headings",
            json!([{"level":1,"text":"The Slice Type","src":"file:///"}]),
        ),
    ] {
        let mut invalid = good.clone();
        invalid[key] = value;
        assert!(read(&invalid).is_err(), "{key}");
    }
    for text in [
        "",
        "name@external",
        "password=example",
        "<a>",
        "bad\u{202e}name",
        "\nsecond",
        "https://other.invalid",
        "ends ",
    ] {
        let mut bad = good.clone();
        bad["headings"][1]["text"] = json!(text);
        assert!(read(&bad).is_err(), "{text}");
    }
}

#[test]
fn r376_no_consumer_headers_or_body_leave_on_a_document_request() {
    let _pairing = super::super::chat::tests::Pairing::isolated();
    let dir =
        crate::orchestration::store::snapshot::temporary(&std::env::temp_dir(), "doc-request-")
            .unwrap();
    let owner = OrchestrationService::open_persistent(dir.path(), "g").unwrap();
    let input = Input {
        page: select("rust-slices").unwrap(),
        route: Choice::Direct.download(&owner).unwrap(),
        companion: Companion::capture().unwrap(),
        vault: owner.vault_epoch(),
        binding: "b".repeat(64),
    };
    let req = fetch::request(&input).unwrap();
    assert_eq!(req.method(), reqwest::Method::GET);
    assert_eq!(req.url().as_str(), input.page.url);
    assert_eq!(req.headers().len(), 4);
    assert_eq!(req.headers()["accept-encoding"], "identity");
    assert_eq!(req.headers()["accept"], "text/html");
    assert!(req.body().is_none());
}
