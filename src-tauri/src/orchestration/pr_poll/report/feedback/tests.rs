use super::*;

fn row(id: u64, s: &str) -> Value {
    json!({"id":id,"state":"COMMENTED","commit_id":"a".repeat(40),"original_commit_id":"a".repeat(40),
        "body":s,"line":7,"path":"private/module.txt","diff_hunk":"private hunk","user":{"login":"private user"},
        "submitted_at":"2025-01-02T15:04:05+08:00","created_at":"2025-01-02T07:04:05Z"})
}

fn collect(reviews: &[Value], comments: &[Value], inline: &[Value]) -> Feedback {
    Feedback::capture(
        &"a".repeat(40),
        Some("sensitive-value"),
        reviews,
        comments,
        inline,
    )
    .unwrap()
}

#[test]
fn r446_three_feedback_namespaces_share_neither_ids_nor_commit_scope() {
    let data = collect(
        &[row(8, "Review")],
        &[row(8, "PR discussion")],
        &[row(8, "Line comment")],
    );
    let expected = chrono::DateTime::parse_from_rfc3339("2025-01-02T07:04:05Z")
        .unwrap()
        .timestamp_millis();
    for (kind, relation, label) in [
        (Kind::Reviews, "current", "Review"),
        (Kind::Discussion, "discussion", "PR discussion"),
        (Kind::Inline, "current", "Line comment"),
    ] {
        let p = data.page(kind, 0).unwrap();
        assert_eq!(p["total"], 1);
        assert_eq!(
            p["rows"][0],
            json!({"id":"8","atMs":expected,"relation":relation,
            "review":if kind==Kind::Reviews{Some("commented")}else{None},
            "visibility":"shown","text":label})
        );
        assert!(!p.to_string().contains("private"));
    }
}

#[test]
fn r446_outdated_lines_reviews_without_commits_and_old_discussions_cannot_cross_scopes() {
    let mut old = row(3, "Old opinion");
    old["commit_id"] = json!("b".repeat(40));
    let mut unknown = row(2, "Unlinked opinion");
    unknown["commit_id"] = Value::Null;
    let mut dismissed = row(1, "Dismissed");
    dismissed["state"] = json!("DISMISSED");
    let mut pending = row(4, "Draft");
    pending["state"] = json!("PENDING");
    let mut moved = row(5, "Moved line");
    moved["original_commit_id"] = json!("b".repeat(40));
    let mut gone = row(6, "Removed line");
    gone["line"] = Value::Null;
    let data = collect(&[old, unknown, dismissed, pending], &[], &[moved, gone]);
    let reviews = data.page(Kind::Reviews, 0).unwrap();
    assert_eq!(reviews["rows"][0]["visibility"], "inactive");
    assert_eq!(reviews["rows"][1]["relation"], "previous");
    assert_eq!(reviews["rows"][2]["relation"], "unlinked");
    assert_eq!(reviews["rows"][3]["review"], "dismissed");
    for kind in [Kind::Reviews, Kind::Inline] {
        let p = data.page(kind, 0).unwrap();
        assert!(
            p["rows"]
                .as_array()
                .unwrap()
                .iter()
                .all(|v| v["text"].is_null())
        );
    }
    assert_eq!(data.page(Kind::Discussion, 0).unwrap()["total"], 0);
}

#[test]
fn r446_hidden_values_never_return_credential_markers_markup_or_terminal_controls() {
    let blocked = [
        "sensitive-value",
        "token=abc",
        "https://example.com",
        "<script>alert(1)</script>",
        "visible\u{202e}deception",
        "hidden\u{200b}marker",
        "a\u{1b}[3m",
        "Read [here](local)",
        "@person",
        "Bearer abcdefghijk",
        "a\rb",
        "private key",
        "-----BEGIN OPENSSH PRIVATE KEY-----",
        "password=1",
        "/home/user/file",
        "ghp_xxxxxxxxxxxxx",
        "mailto:user",
        "123456789012",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    ];
    for s in blocked {
        let report = collect(&[], &[row(1, s)], &[])
            .page(Kind::Discussion, 0)
            .unwrap();
        assert_eq!(report["rows"][0]["visibility"], "withheld");
        assert!(report["rows"][0]["text"].is_null());
    }
}

#[test]
fn r446_empty_oversized_and_invalid_bodies_retain_only_exact_numeric_metadata() {
    let mut bad = row(1, "wrong");
    bad["body"] = json!({"html":"private"});
    bad["created_at"] = json!("invalid");
    let allowed = "公开说明 ".repeat(51);
    assert_eq!(allowed.len(), 13 * 51);
    let rows = [
        row(u64::MAX, "请检查重试。\r\nThanks."),
        row(3, "   "),
        row(2, &allowed),
        bad,
    ];
    let projection = collect(&[], &rows, &[]).page(Kind::Discussion, 0).unwrap();
    let page = &projection["rows"];
    assert_eq!(page[0]["id"], u64::MAX.to_string());
    assert_eq!(page[0]["text"], "请检查重试。\nThanks.");
    assert_eq!(page[1]["visibility"], "empty");
    assert_eq!(page[2]["visibility"], "long");
    assert_eq!(page[3]["visibility"], "withheld");
    assert!(page[3]["atMs"].is_null());
    for i in [1, 2, 3] {
        assert!(page[i]["text"].is_null());
    }
}

#[test]
fn r446_ordered_pages_are_complete_and_bounded_with_no_duplicate_or_ambiguous_rows() {
    let rows = (1..=17).map(|id| row(id, "ok")).collect::<Vec<_>>();
    let data = collect(&rows, &[], &[]);
    for (offset, length, next) in [(0, 8, Some(8)), (8, 8, Some(16)), (16, 1, None)] {
        let p = data.page(Kind::Reviews, offset).unwrap();
        assert_eq!(p["total"], 17);
        assert_eq!(p["rows"].as_array().unwrap().len(), length);
        assert_eq!(p["rows"][0]["id"], (17 - offset).to_string());
        assert_eq!(p["next"], json!(next));
    }
    for bad in [1, 9, 17, 24, usize::MAX] {
        assert!(data.page(Kind::Reviews, bad).is_none());
    }
    assert!(data.page(Kind::Inline, 8).is_none());
    assert!(
        Feedback::capture(&"a".repeat(40), None, &[], &[], &[row(9, "x"), row(9, "x")]).is_err()
    );
    assert!(Feedback::capture(&"a".repeat(40), None, &[row(0, "x")], &[], &[]).is_err());
    assert!(Feedback::capture("unknown", None, &[], &[], &[]).is_err());
    assert!(Feedback::capture(&"a".repeat(40), None, &[], &vec![row(1, "x"); 1001], &[]).is_err());
}
