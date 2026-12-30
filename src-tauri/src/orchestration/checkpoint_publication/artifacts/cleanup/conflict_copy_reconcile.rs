//! Confirming one side is independent of both other sides and stage zero.
use super::super::super::recovery::interrupted as review;
use super::*;

fn pending(f: &Fixture, sub: &str, side: &str) -> Value {
    let draft = view(f, sub, side);
    review::block(f, POLICY, "stored");
    assert!(scoped(f, sub, side, save_copy(&draft)).is_err());
    review::resume(f);
    let previous = offer(f, sub, side);
    assert_eq!(previous["status"], "uncertain");
    assert_eq!(previous["operationId"], draft["operationId"]);
    assert!(record(f, side).unwrap()["flushed"].is_object());
    previous
}

fn checked(f: &Fixture, sub: &str, side: &str, prior: &Value) -> (Value, Value) {
    let scope = scoped(f, sub, side, review::probe(prior)).unwrap();
    assert_eq!(scope["status"], "receiptScope");
    assert_eq!(scope["side"], side);
    assert_eq!(scope["operationId"], prior["operationId"]);
    assert!(scope.get("text").is_none());
    let body = scoped(f, sub, side, review::examine(&scope)).unwrap();
    assert_eq!(body["status"], "receiptPreview");
    assert_eq!(body["operationId"], prior["operationId"]);
    assert_eq!(body["side"], side);
    (scope, body)
}

#[test]
fn r926_only_the_reviewed_conflict_side_can_be_registered_and_reopened() {
    for version in [2, 3, 4] {
        let f = complete(version, Some(WORKING));
        let sub = subscriber(&f);
        let originals = PARTS.map(|(side, _)| pending(&f, &sub, side));
        let f = reopen(f);
        let sub = subscriber(&f);
        for (index, (side, bytes)) in PARTS.into_iter().enumerate() {
            let prior = &originals[index];
            let contents = std::str::from_utf8(bytes).unwrap();
            let file = destination(&f, prior);
            let initial = review::identity(&file);
            let (scope, view) = checked(&f, &sub, side, prior);
            assert_eq!(view["text"], contents);
            for (name, other) in PARTS {
                if name != side {
                    assert!(
                        !view
                            .to_string()
                            .contains(std::str::from_utf8(other).unwrap().trim())
                    );
                    assert!(scoped(&f, &sub, name, review::confirm(&scope, &view)).is_err());
                }
            }
            let approved = review::confirm(&scope, &view);
            assert!(send(&f, &sub, approved.clone()).is_err());
            assert!(scoped(&f, &sub, side, save_copy(&view)).is_err());
            let result = scoped(&f, &sub, side, approved.clone()).unwrap();
            assert_eq!(result["status"], "registered");
            assert_eq!(result["side"], side);
            assert_eq!(result["filesChanged"], false);
            assert!(result.get("text").is_none());
            assert!(!result.to_string().contains(NAME));
            assert!(scoped(&f, &sub, side, approved).is_err());
            assert_eq!(review::identity(&file), initial);
            assert_eq!(fs::read(&file).unwrap(), bytes);
            for (other, _) in &PARTS[index + 1..] {
                assert!(record(&f, other).unwrap()["stored"].is_null());
            }
        }
        let f = reopen(f);
        let sub = subscriber(&f);
        for (index, (side, bytes)) in PARTS.into_iter().enumerate() {
            let old = offer(&f, &sub, side);
            assert_eq!(old["stored"], originals[index]["operationId"]);
            let opened = scoped(&f, &sub, side, read_copy(&old)).unwrap();
            assert_eq!(opened["status"], "opened");
            assert_eq!(opened["text"].as_str().unwrap().as_bytes(), bytes);
        }
        assert_eq!(fs::read(f.origin.checkout.join(NAME)).unwrap(), WORKING);
        active(&f);
    }
}

#[test]
fn r926_selected_copy_remains_unconfirmed_if_an_unselected_original_or_its_hold_changed() {
    for issue in ["object", "index", "hold", "audit", "registration"] {
        let f = complete(4, None);
        let sub = subscriber(&f);
        let prior = pending(&f, &sub, "theirs");
        let (scope, view) = checked(&f, &sub, "theirs", &prior);
        let expected = record(&f, "theirs");
        let file = destination(&f, &view);
        let identity = review::identity(&file);
        let replace = |at: &Path, mode| {
            let bytes = fs::read(at).unwrap();
            fs::rename(at, f._temp.path().join("old")).unwrap();
            create(at, &bytes, mode);
        };
        match issue {
            "object" => replace(&object_path(&f, SECOND), 0o400),
            "index" => replace(&path(&f), 0o600),
            "hold" => f.set(
                "UPDATE audit_log SET result='overlap' WHERE policy='worktree.staging.hold.v1'",
            ),
            "audit" => f.set("DELETE FROM audit_log WHERE policy='worktree.preserved.index.v1'"),
            _ => replace(&path(&f).with_file_name("HEAD"), 0o600),
        }
        assert!(
            scoped(&f, &sub, "theirs", review::confirm(&scope, &view)).is_err(),
            "{issue}"
        );
        assert_eq!(record(&f, "theirs"), expected);
        assert_eq!(review::identity(&file), identity);
        assert_eq!(fs::read(file).unwrap(), THIRD);
        active(&f);
    }
}

#[test]
fn r926_receipt_checks_do_not_fill_a_missing_side_or_alias_another_pending_operation() {
    let mut f = prepared(2, NAME, [None, Some(SECOND), Some(THIRD)], None, "");
    bind(&f);
    unresolved(&mut f);
    let sub = subscriber(&f);
    let left = pending(&f, &sub, "ours");
    let right = pending(&f, &sub, "theirs");
    assert!(scoped(&f, &sub, "base", review::probe(&left)).is_err());
    assert!(scoped(&f, &sub, "ours", review::probe(&right)).is_err());
    assert!(scoped(&f, &sub, "theirs", review::probe(&left)).is_err());
    let (a, b) = checked(&f, &sub, "ours", &left);
    let (c, d) = checked(&f, &sub, "theirs", &right);
    assert!(scoped(&f, &sub, "ours", review::dismiss(&b)).is_err());
    assert!(scoped(&f, &sub, "ours", review::confirm(&a, &b)).is_err());
    let mut altered = c.clone();
    altered["side"] = json!("ours");
    assert!(scoped(&f, &sub, "theirs", review::confirm(&altered, &d)).is_err());
    assert!(scoped(&f, &sub, "theirs", review::confirm(&c, &d)).is_err());
    assert!(record(&f, "base").is_none());
    assert!(record(&f, "ours").unwrap()["stored"].is_null());
    assert!(record(&f, "theirs").unwrap()["stored"].is_null());
    active(&f);
}
