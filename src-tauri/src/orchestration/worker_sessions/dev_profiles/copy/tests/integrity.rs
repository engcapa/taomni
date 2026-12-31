use super::*;

#[tokio::test]
async fn r1366_destinations_cannot_skip_source_consent_or_reuse_a_replaced_token() {
    let f = library();
    let first = f.copy(inspect()).unwrap();
    assert!(f.copy(save(&first)).is_err());
    assert!(f.copy(approve(&first)).is_err());
    for field in [
        "publicDevelopment",
        "acknowledgeHistory",
        "operationId",
        "binding",
    ] {
        let before = f.copy(inspect()).unwrap();
        let mut bad = approve(&before);
        bad[field] = if bad[field].is_boolean() {
            json!(false)
        } else {
            json!("wrong")
        };
        assert!(f.copy(bad).is_err());
        assert!(f.copy(approve(&before)).is_err());
    }
    for field in ["saveInLibrary", "noConnection", "operationId", "binding"] {
        let before = f.proposal();
        let mut bad = save(&before);
        bad[field] = if bad[field].is_boolean() {
            json!(false)
        } else {
            json!("wrong")
        };
        assert!(f.copy(bad).is_err());
        assert!(f.copy(save(&before)).is_err());
    }
    let earlier = f.proposal();
    let next = f.proposal();
    assert!(f.copy(save(&earlier)).is_err());
    let mut mixed = save(&next);
    mixed["binding"] = earlier["receipt"]["binding"].clone();
    assert!(f.copy(mixed).is_err());
    assert!(f.copy(save(&next)).is_err());
    f.no_write();
}

#[tokio::test]
async fn r1366_both_cancel_points_deadlines_and_old_profile_controls_block_cross_approval() {
    let f = library();
    for second in [false, true] {
        let view = || {
            if second {
                f.proposal()
            } else {
                f.copy(inspect()).unwrap()
            }
        };
        let step = |v: &Value| if second { save(v) } else { approve(v) };
        let pending = view();
        let cancel = json!({"type":"dismiss","review":pending["review"],
            "operationId":pending["receipt"]["operationId"]});
        assert_eq!(f.copy(cancel.clone()).unwrap()["status"], "dismissed");
        assert!(f.copy(cancel).is_err());
        assert!(f.copy(step(&pending)).is_err());
        let pending = view();
        harness::expire(&f.service);
        assert!(f.copy(step(&pending)).is_err());
        let pending = view();
        let _ = f.list();
        assert!(f.copy(step(&pending)).is_err());
    }
    let earlier = f.call(create("Earlier", 5173)).unwrap();
    let _ = f.proposal();
    assert!(f.call(apply(&earlier)).is_err());
    f.no_write();
}

#[tokio::test]
async fn r1366_case_insensitive_source_or_copy_collisions_do_not_identify_a_unique_pair() {
    let f = library();
    for name in ["DEV ATLAS", "Dev Atlas", "dev · preview", "Dev · Preview"] {
        let mut other = editor();
        other.id = Uuid::new_v4().to_string();
        other.name = name.into();
        db::save_session(&f.core, &other).unwrap();
        assert!(f.copy(inspect()).is_err());
        assert_eq!(f.count(), 2);
        db::delete_session(&f.core, &other.id).unwrap();
    }
    f.no_write();
}

#[tokio::test]
async fn r1366_source_edit_revert_and_replacement_between_either_decision_never_publish() {
    let f = library();
    for second in [false, true] {
        let pending = if second {
            f.proposal()
        } else {
            f.copy(inspect()).unwrap()
        };
        f.core
            .execute_batch("UPDATE sessions SET options_json='{}'")
            .unwrap();
        db::save_session(&f.core, &editor()).unwrap();
        let request = if second {
            save(&pending)
        } else {
            approve(&pending)
        };
        assert!(f.copy(request).is_err());
    }
    let target = f.proposal();
    db::update_last_connected(&f.core, ID, CREATED + 2).unwrap();
    assert!(f.copy(save(&target)).is_err());
    f.no_write();
}

#[tokio::test]
async fn r1366_racing_editor_insert_and_pending_writer_do_not_overwrite_or_retry() {
    let f = library();
    let pending = f.proposal();
    let mut other = editor();
    other.id = pending["receipt"]["copyId"].as_str().unwrap().into();
    other.name = "Unrelated".into();
    db::save_session(&f.core, &other).unwrap();
    assert!(f.copy(save(&pending)).is_err());
    assert_eq!(
        db::get_session(&f.core, &other.id).unwrap().name,
        "Unrelated"
    );
    db::delete_session(&f.core, &other.id).unwrap();
    let preview = f.proposal();
    f.core.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(f.copy(save(&preview)).is_err());
    f.core.execute_batch("ROLLBACK").unwrap();
    assert!(f.copy(save(&preview)).is_err());
    f.no_write();
}

#[tokio::test]
async fn r1366_an_unexpected_trigger_or_unknown_index_invalidates_the_original_catalog() {
    let f = library();
    let pending = f.proposal();
    f.core
        .execute_batch(
            "CREATE TRIGGER never_allowed AFTER INSERT ON sessions
       BEGIN DELETE FROM sessions WHERE id=NEW.id; END;",
        )
        .unwrap();
    assert!(f.copy(save(&pending)).is_err());
    assert!(f.copy(inspect()).is_err());
    f.core
        .execute_batch("DROP TRIGGER never_allowed; CREATE INDEX unexpected ON sessions(username)")
        .unwrap();
    assert!(f.copy(inspect()).is_err());
    f.no_write();
}

#[tokio::test]
async fn r1366_failed_private_authorization_journal_rolls_back_the_insert_and_consumes_consent() {
    let f = library();
    let second = f.proposal();
    f.service.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER reject_copy BEFORE INSERT ON audit_log WHEN NEW.policy='session.library_copy.v1'
          BEGIN SELECT RAISE(ABORT,'reject'); END;"
    ).unwrap();
    assert!(f.copy(save(&second)).is_err());
    f.service
        .store_guard()
        .unwrap()
        .conn
        .execute_batch("DROP TRIGGER reject_copy")
        .unwrap();
    assert!(f.copy(save(&second)).is_err());
    assert!(f.copy(read_back(&second)).is_err());
    f.no_write();
}

#[tokio::test]
async fn r1366_a_readback_must_match_original_identity_exact_approval_and_both_rows() {
    let mut f = library();
    let second = f.proposal();
    f.copy(save(&second)).unwrap();
    let read = read_back(&second);
    for key in ["binding", "issuedAtMs", "copyId", "operationId"] {
        let mut changed = read.clone();
        changed["receipt"][key] = if key == "issuedAtMs" {
            json!(1)
        } else {
            json!(Uuid::new_v4().to_string())
        };
        assert!(f.copy(changed).is_err());
    }
    let mut changed = read.clone();
    changed["label"] = json!("Other");
    assert!(f.copy(changed).is_err());
    assert!(
        f.send_copy(
            f.raw_copy(read.clone()),
            f.service.vault_epoch(),
            10,
            10,
            true
        )
        .is_err()
    );
    let old = f.subscription.clone();
    f.subscription = f.service.subscribe("main").unwrap().subscription_id;
    assert!(f.copy(read.clone()).is_err());
    f.subscription = old;
    assert_eq!(f.copy(read.clone()).unwrap()["status"], "matched");
    f.core
        .execute("UPDATE sessions SET username='changed' WHERE id=?1", [ID])
        .unwrap();
    assert!(f.copy(read).is_err());
    assert_eq!(f.count(), 2);
}

#[tokio::test]
async fn r1366_same_name_and_endpoint_are_insufficient_without_the_exact_current_audit() {
    let f = library();
    let second = f.proposal();
    f.copy(save(&second)).unwrap();
    let operation = second["receipt"]["operationId"].as_str().unwrap();
    f.service
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         VALUES(?1,'desktop:main','session.library_copy.v1','authorized','{}',?2)",
            rusqlite::params![operation, now_ms()],
        )
        .unwrap();
    assert!(f.copy(read_back(&second)).is_err());
    assert!(f.copy(save(&second)).is_err());
    assert_eq!(f.count(), 2);
}
