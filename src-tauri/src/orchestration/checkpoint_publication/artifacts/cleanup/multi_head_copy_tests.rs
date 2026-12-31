use super::*;

fn prepared_merge() -> Fixture {
    let mut f = prepared(
        4,
        NAME,
        [Some(FIRST), Some(SECOND), Some(THIRD)],
        Some(WORKING),
        "",
    );
    super::super::multi_head::prepare(&mut f, 3, false);
    bind(&f);
    unresolved(&mut f);
    f
}

#[test]
fn r1271_each_public_stage_requires_its_own_consent_and_never_exports_the_marker_list() {
    let f = prepared_merge();
    let sub = subscriber(&f);
    let file = path(&f).with_file_name("MERGE_HEAD");
    let heads = fs::read_to_string(&file).unwrap();
    let before = f.state();
    for (side, bytes) in PARTS {
        let draft = view(&f, &sub, side);
        assert_eq!(draft["text"], std::str::from_utf8(bytes).unwrap());
        for head in heads.lines() {
            assert!(!draft.to_string().contains(head));
        }
        let receipt = scoped(&f, &sub, side, save_copy(&draft)).unwrap();
        assert_eq!(receipt["status"], "saved");
        assert_eq!(receipt["sourceChanged"], false);
        assert_eq!(receipt["quarantined"], true);
        assert_eq!(fs::read(destination(&f, &draft)).unwrap(), bytes);
        assert!(scoped(&f, &sub, side, save_copy(&draft)).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), heads);
    }
    assert_eq!(f.state(), before);
    active(&f);
}

#[test]
fn r1271_removing_one_head_after_review_preserves_the_source_and_creates_no_copy() {
    let f = prepared_merge();
    let sub = subscriber(&f);
    let draft = view(&f, &sub, "theirs");
    let file = path(&f).with_file_name("MERGE_HEAD");
    let heads = fs::read_to_string(&file).unwrap();
    fs::write(
        &file,
        format!("{}\n", heads.lines().take(2).collect::<Vec<_>>().join("\n")),
    )
    .unwrap();
    let receipt = scoped(&f, &sub, "theirs", save_copy(&draft));
    assert!(!receipt.is_ok_and(|v| v["status"] == "saved"));
    assert!(!destination(&f, &draft).exists());
    assert_eq!(fs::read(f.origin.checkout.join(NAME)).unwrap(), WORKING);
    active(&f);
}
