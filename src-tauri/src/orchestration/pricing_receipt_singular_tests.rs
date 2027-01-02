//! The legacy singular archive uses the same issuer trust and atomic writer
//! as the batch. An unseen receipt can be validated but never imported.
use super::*;
use rusqlite::types::Value as SqlValue;

fn signed_payload(key: &SigningKey, payload: String) -> String {
    let signature = key.sign(&[DOMAIN, payload.as_bytes()].concat());
    json!({"payload":payload,"signatureHex":hex::encode(signature.to_bytes())}).to_string()
}

fn current_with(f: &Fixture, entry: &str) -> Vec<u8> {
    let outer: Value = serde_json::from_slice(&f.body(4, 90)).unwrap();
    let mut payload = outer["payload"].as_str().unwrap().to_string();
    assert_eq!(payload.pop(), Some('}'));
    payload.push_str(&format!(",\"restoreReceipt\":{entry}}}"));
    signed_payload(&f.0, payload).into_bytes()
}

fn entry(sequence: i64, raw: &str) -> String {
    json!({"sequence":sequence,"envelope":raw}).to_string()
}

fn altered(f: &Fixture, field: &str, value: Value) -> String {
    let outer: Value = serde_json::from_slice(&f.body(2, 20)).unwrap();
    let mut payload: Value = serde_json::from_str(outer["payload"].as_str().unwrap()).unwrap();
    payload[field] = value;
    signed_payload(&f.0, payload.to_string())
}

fn pricing_rows(db: &OrchestrationStore) -> Vec<Vec<Vec<SqlValue>>> {
    [
        "usage_pricing_table",
        "usage_pricing_windows",
        "usage_pricing_current",
        "signed_price_receipts",
        "audit_log",
    ]
    .into_iter()
    .map(|table| {
        let mut stmt = db
            .conn
            .prepare(&format!("SELECT * FROM {table} ORDER BY 1"))
            .unwrap();
        let columns = stmt.column_count();
        stmt.query_map([], |row| {
            (0..columns)
                .map(|index| row.get::<_, SqlValue>(index))
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
    })
    .collect()
}

fn reject(f: &Fixture, db: &mut OrchestrationStore, archive: &str, label: &str) {
    let before = pricing_rows(db);
    assert!(
        db.publish_price_response(SOURCE, &current_with(f, archive), 400)
            .is_err(),
        "{label}"
    );
    assert!(db.conn.is_autocommit());
    assert_eq!(pricing_rows(db), before, "{label}");
}

#[test]
fn r2941_singular_archive_is_a_strict_named_object_in_an_authenticated_feed() {
    let f = Fixture::new();
    let raw = String::from_utf8(f.body(2, 20)).unwrap();
    let mut db = OrchestrationStore::open_in_memory("shape").unwrap();
    for (label, archive) in [
        ("positional", json!([2, raw]).to_string()),
        ("null", "null".into()),
        ("missing", json!({"sequence":2}).to_string()),
        (
            "unknown field",
            json!({"sequence":2,"envelope":raw,"issuer":"fixture"}).to_string(),
        ),
        (
            "duplicate sequence",
            format!(
                "{{\"sequence\":2,\"sequence\":2,\"envelope\":{}}}",
                json!(raw)
            ),
        ),
    ] {
        reject(&f, &mut db, &archive, label);
    }
}

#[test]
fn r2942_unseen_singular_archive_must_authenticate_exact_identity_and_edition() {
    let f = Fixture::new();
    let raw = String::from_utf8(f.body(2, 20)).unwrap();
    let outer: Value = serde_json::from_str(&raw).unwrap();
    let fake_signature = json!({
        "payload":outer["payload"],
        "signatureHex":"00".repeat(64)
    })
    .to_string();
    let other_key = SigningKey::from_bytes(&[36; 32]);
    let bad_key = signed_payload(&other_key, outer["payload"].as_str().unwrap().into());
    for historical in [false, true] {
        let mut db = OrchestrationStore::open_in_memory("identity").unwrap();
        if historical {
            db.publish_price_response(SOURCE, &f.body(3, 30), 300)
                .unwrap();
        }
        for (label, archive) in [
            ("not an envelope", entry(2, "not an envelope")),
            (
                "unsigned payload",
                entry(2, outer["payload"].as_str().unwrap()),
            ),
            ("bad signature", entry(2, &fake_signature)),
            ("wrong signing key", entry(2, &bad_key)),
            (
                "wrong key id",
                entry(2, &altered(&f, "keyId", json!("other"))),
            ),
            (
                "wrong issuer",
                entry(2, &altered(&f, "issuer", json!("other"))),
            ),
            (
                "wrong endpoint",
                entry(2, &altered(&f, "endpoint", json!("https://other.invalid/"))),
            ),
            ("wrong enclosed sequence", entry(1, &raw)),
            (
                "future enclosed sequence",
                entry(2, &String::from_utf8(f.body(5, 50)).unwrap()),
            ),
            ("zero sequence", entry(0, &raw)),
            ("current sequence", entry(4, &raw)),
            ("future sequence", entry(5, &raw)),
        ] {
            reject(&f, &mut db, &archive, label);
        }
    }
}

#[test]
fn r2943_unseen_singular_archive_respects_current_floor_even_without_local_receipt() {
    let f = Fixture::new();
    let old = String::from_utf8(f.body(2, 20)).unwrap();
    for historical in [false, true] {
        f.pin(1, false);
        let mut db = OrchestrationStore::open_in_memory("floor").unwrap();
        if historical {
            db.publish_price_response(SOURCE, &f.body(3, 30), 300)
                .unwrap();
        }
        f.pin(3, false);
        reject(
            &f,
            &mut db,
            &entry(2, &old),
            "current floor excludes edition 2",
        );
    }
}

#[test]
fn r2944_authentic_unseen_singular_archive_only_publishes_the_current_edition() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().canonicalize().unwrap().join("private");
    #[cfg(windows)]
    taomni_profile_locks::windows_private_files::create_sqlite_directory(&parent).unwrap();
    #[cfg(not(windows))]
    std::fs::create_dir(&parent).unwrap();
    let db_path = parent.join("singular.sqlite");
    let mut db = OrchestrationStore::open(&db_path, "singular").unwrap();
    let current = current_with(&f, &entry(2, &String::from_utf8(f.body(2, 20)).unwrap()));
    db.publish_price_response(SOURCE, &current, 400).unwrap();
    drop(db);
    let db = OrchestrationStore::open(&db_path, "singular").unwrap();
    let rows = pricing_rows(&db);
    assert_eq!(rows.iter().map(Vec::len).collect::<Vec<_>>(), [1; 5]);
    let latest = db.latest_pricing_snapshot();
    assert_eq!(latest.version, "signed:fixture:4");
    assert_eq!(latest.window_id, Some(1));
    assert!(latest.is_verified());
    assert!(
        db.pricing_snapshot_for_version("signed:fixture:2")
            .is_none()
    );
    let decision: String = db
        .conn
        .query_row("SELECT decision FROM audit_log", [], |r| r.get(0))
        .unwrap();
    assert_eq!(decision, "verified");
}
