use super::*;

#[test]
fn r68_undo_requires_same_path_two_digests_and_no_user_selected_backup() {
    let args = format!(
        "orchestration document-undo --lease-stdin --json --path doc.md --undo-id {} --expected-sha256 {} --restore-sha256 {}",
        uuid::Uuid::new_v4(),
        "a".repeat(64),
        "b".repeat(64)
    );
    let parse_args = |s: &str| parse(&s.split_whitespace().map(String::from).collect::<Vec<_>>());
    let (_, first) = parse_args(&args).unwrap();
    assert!(first.get("approvalId").is_none());
    assert!(first.get("undoStatus").is_none());
    let status = parse_args(&format!("{args} --status")).unwrap().1;
    assert_eq!(status["undoStatus"], true);
    assert!(status.get("approvalId").is_none());
    assert!(parse_args(&format!("{args} --status --approval-id appr-a")).is_err());
    assert!(parse_args(&format!("{args} --status --status")).is_err());
    assert_eq!(
        parse_args(&format!("{args} --approval-id appr-a"))
            .unwrap()
            .1["approvalId"],
        "appr-a"
    );
    for extra in [
        "--content new",
        "--root /tmp",
        "--backup file",
        "--path alternate",
        "--human-confirmed",
        "--approval-id",
    ] {
        assert!(parse_args(&format!("{args} {extra}")).is_err());
    }
    assert!(parse_args(&args.replace("doc.md", "../doc.md")).is_err());
    assert!(parse_args(&args.replace(&"a".repeat(64), "stale")).is_err());
}

#[test]
fn r76_document_proposals_bind_body_and_confirmation_without_inline_text() {
    let parse = |s: &str| {
        parse_with(
            &s.split_whitespace().map(String::from).collect::<Vec<_>>(),
            |name| {
                assert_eq!(name, "source");
                Ok("fixture".into())
            },
        )
    };
    let args = "orchestration document-edit --path nested/file --expected-sha256 ABSENT --body-file source";
    let (command, proposal) = parse(args).unwrap();
    assert_eq!(command, "domain.execute");
    assert_eq!(
        proposal,
        json!({"action":"document.edit","path":"nested/file","reviewDocument":true,
        "expectedSha256":"ABSENT","content":"fixture"})
    );
    let (_, approved) = parse(&format!("{args} --approval-id appr-1")).unwrap();
    assert_eq!(approved["approvalId"], "appr-1");
    assert_eq!(
        parse(&args.replace("document-edit", "note-write"))
            .unwrap()
            .1["action"],
        "notes.write"
    );
    for extra in [
        "--status",
        "--human-confirmed",
        "--body inline",
        "--undo-id x",
        "--restore-sha256 x",
    ] {
        assert!(parse(&format!("{args} {extra}")).is_err());
    }
    for source in ["../x", "parent/file", "/etc/file", "..", "C:relative"] {
        assert!(parse(&args.replace("source", source)).is_err());
    }
}
