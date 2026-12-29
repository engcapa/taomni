use super::*;

#[tokio::test]
async fn r621_edits_and_credential_fields_hide_the_entire_original_and_forbid_copying() {
    for change in [
        "name='Dev · Edited'",
        "session_type='SSH'",
        "host='http://127.0.0.1:9999/'",
        "host='http://other:1234/'",
        "username='other'",
        "auth_method='\"Agent\"'",
        "options_json='{\"token\":\"vault:test\"}'",
        "group_path='production'",
        "port=80",
        "updated_at=updated_at+1",
        "created_at=created_at-1",
        "sort_order=10",
    ] {
        let f = setup();
        let saved = f.save("Initial");
        f.core
            .execute_batch(&format!("UPDATE sessions SET {change}"))
            .unwrap();
        let listed = f.list();
        assert_eq!(listed["items"][0]["status"], "unavailable", "{change}");
        for secret in [
            "Initial",
            "Edited",
            "SSH",
            "vault:",
            "127.0.0.1",
            "other",
            "production",
        ] {
            assert!(!listed.to_string().contains(secret));
        }
        assert!(f.get(&saved).is_err());
        assert!(f.call(duplicate(&saved, "Do not copy")).is_err());
        assert_eq!(f.count(), 1);
    }
}

#[tokio::test]
async fn r621_changed_then_reverted_source_and_pending_editor_writes_invalidate_confirmation() {
    let f = setup();
    let saved = f.save("Existing");
    let first = f.call(duplicate(&saved, "Local test")).unwrap();
    f.core
        .execute_batch(
            "UPDATE sessions SET host='http://127.0.0.1:4011/';
        UPDATE sessions SET host='http://127.0.0.1:5173/'",
        )
        .unwrap();
    assert!(f.call(apply(&first)).is_err());
    assert_eq!(f.get(&saved).unwrap()["profile"], saved);
    let second = f.call(duplicate(&saved, "Local test")).unwrap();
    f.core.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(f.call(apply(&second)).is_err());
    f.core.execute_batch("ROLLBACK").unwrap();
    assert!(f.call(apply(&second)).is_err());
    assert_eq!(f.count(), 1);
    assert_eq!(f.list()["items"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn r621_unexpected_schema_and_database_substitution_never_reuse_review_authority() {
    let f = setup();
    let stage = f.call(create("Example", 9000)).unwrap();
    f.core
        .execute_batch(
            "CREATE TRIGGER foreign_receipt AFTER INSERT ON sessions BEGIN SELECT 1; END",
        )
        .unwrap();
    assert!(f.call(apply(&stage)).is_err());
    assert!(f.call(create("Example", 9000)).is_err());
    f.core
        .execute_batch("DROP TRIGGER foreign_receipt")
        .unwrap();
    let stage = f.call(create("Example", 9000)).unwrap();
    let original = f.root.join("taomni.db");
    let moved = f.root.join("earlier.db");
    fs::rename(&original, &moved).unwrap();
    fs::copy(&moved, &original).unwrap();
    assert!(f.call(apply(&stage)).is_err());
    assert!(f.call(create("Another", 9001)).is_err());
    assert_eq!(f.count(), 0);
    assert!(
        db::list_sessions(&Connection::open(original).unwrap(), None)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn r621_authorization_failure_rolls_back_and_an_orphaned_grant_never_becomes_a_session() {
    let f = setup();
    let first = f.call(create("Example", 8234)).unwrap();
    f.service.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER refuse BEFORE INSERT ON audit_log WHEN new.policy='session.dev_browser.v1'
          BEGIN SELECT RAISE(ABORT,'blocked'); END;"
    ).unwrap();
    assert!(f.call(apply(&first)).is_err());
    f.service
        .store_guard()
        .unwrap()
        .conn
        .execute_batch("DROP TRIGGER refuse")
        .unwrap();
    assert_eq!(f.count(), 0);
    assert_eq!(f.list()["items"], json!([]));

    let second = f.call(create("Example", 8234)).unwrap();
    let plan = f
        .service
        .worker_sessions
        .dev_profiles
        .review
        .lock()
        .unwrap()
        .take()
        .unwrap();
    let orphan = Grant::new(&plan).unwrap();
    f.service.commit(|s| orphan.record(s)).unwrap();
    drop(plan);
    let list = f.list();
    assert_eq!(list["items"][0]["status"], "unavailable");
    assert!(list["items"][0].get("name").is_none());
    assert!(f.call(apply(&second)).is_err());
    assert!(f.get(&second).is_err());
    assert_eq!(f.count(), 0);
}

#[tokio::test]
async fn r621_list_paginates_only_local_authorizations_and_backup_cannot_restore_approval() {
    let f = setup();
    let mut ids = std::collections::BTreeSet::new();
    for i in 0..11 {
        let value = f.save(&format!("Entry {i}"));
        ids.insert(value["operationId"].as_str().unwrap().to_string());
    }
    let first = f.list();
    let rows = first["items"].as_array().unwrap();
    assert_eq!(rows.len(), 10);
    assert_eq!(first["more"], true);
    let second = f
        .call(json!({"type":"session.list","after":rows[9]["operationId"]}))
        .unwrap();
    assert_eq!(second["items"].as_array().unwrap().len(), 1);
    assert_eq!(second["more"], false);
    for item in rows.iter().chain(second["items"].as_array().unwrap()) {
        assert!(ids.remove(item["operationId"].as_str().unwrap()));
    }
    assert!(ids.is_empty());
    assert!(
        f.call(json!({"type":"session.list","after":Uuid::new_v4().to_string()}))
            .is_err()
    );
    let export = f._temp.path().join("backup.db");
    f.service
        .store_guard()
        .unwrap()
        .backup_to_path(&export)
        .unwrap();
    let conn = Connection::open(&export).unwrap();
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE key GLOB 'browser.profile.v1.*'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    assert_eq!(f.count(), 11);
}

#[tokio::test]
async fn r621_paired_local_grant_is_required_and_audit_does_not_record_names_or_endpoints() {
    for sql in [
        "DELETE FROM audit_log WHERE policy='session.dev_browser.v1'",
        "UPDATE audit_log SET actor='foreign' WHERE policy='session.dev_browser.v1'",
        "UPDATE audit_log SET result='{}' WHERE policy='session.dev_browser.v1'",
        "UPDATE settings SET updated_at=updated_at+1 WHERE key GLOB 'browser.profile.v1.*'",
        "UPDATE settings SET value_json=json_set(value_json,'$.session','unexpected') WHERE key GLOB 'browser.profile.v1.*'",
    ] {
        let f = setup();
        let row = f.save("Sensitive label");
        let store = f.service.store_guard().unwrap();
        let audit: String = store
            .conn
            .query_row(
                "SELECT result FROM audit_log WHERE operation_id=?1",
                [row["operationId"].as_str().unwrap()],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!audit.contains("Sensitive label") && !audit.contains("127.0.0.1"));
        assert!(audit.contains("session.create"));
        store.conn.execute_batch(sql).unwrap();
        drop(store);
        assert!(f.get(&row).is_err());
        assert!(f.call(duplicate(&row, "Other")).is_err());
        assert_eq!(f.count(), 1);
    }
}
