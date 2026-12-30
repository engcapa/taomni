use super::*;

fn paired(marker: &str) -> Fixture {
    let mut f = prepared(
        4,
        NAME,
        [Some(FIRST), Some(SECOND), Some(THIRD)],
        Some(WORKING),
        "",
    );
    super::super::replay::operation(&mut f, marker, false);
    bind(&f);
    unresolved(&mut f);
    f
}

#[test]
fn r1131_separate_public_copy_reviews_preserve_both_replay_operations_and_all_source_bytes() {
    for marker in ["CHERRY_PICK_HEAD", "REVERT_HEAD"] {
        let f = paired(marker);
        let sub = subscriber(&f);
        let index = fs::read(path(&f)).unwrap();
        let replay = path(&f).with_file_name(marker);
        let target = fs::read(&replay).unwrap();
        let before = f.state();
        for (side, body) in PARTS {
            let draft = view(&f, &sub, side);
            assert_eq!(draft["text"], std::str::from_utf8(body).unwrap());
            let reply = scoped(&f, &sub, side, save_copy(&draft)).unwrap();
            assert_eq!(reply["status"], "saved");
            assert_eq!(reply["sourceChanged"], false);
            assert_eq!(reply["quarantined"], true);
            assert_eq!(fs::read(destination(&f, &draft)).unwrap(), body);
            assert!(scoped(&f, &sub, side, save_copy(&draft)).is_err());
            assert_eq!(fs::read(&replay).unwrap(), target);
            assert_eq!(fs::read(path(&f)).unwrap(), index);
            assert_eq!(fs::read(f.origin.checkout.join(NAME)).unwrap(), WORKING);
        }
        assert_eq!(f.state(), before);
        active(&f);
    }
}

#[test]
fn r1131_switching_the_replay_marker_after_plaintext_review_forbids_the_private_write() {
    let f = paired("CHERRY_PICK_HEAD");
    let sub = subscriber(&f);
    let draft = view(&f, &sub, "theirs");
    fs::rename(
        path(&f).with_file_name("CHERRY_PICK_HEAD"),
        path(&f).with_file_name("REVERT_HEAD"),
    )
    .unwrap();
    let result = scoped(&f, &sub, "theirs", save_copy(&draft));
    assert!(!result.is_ok_and(|receipt| receipt["status"] == "saved"));
    assert!(!destination(&f, &draft).exists());
    assert_eq!(fs::read(f.origin.checkout.join(NAME)).unwrap(), WORKING);
    active(&f);
}
