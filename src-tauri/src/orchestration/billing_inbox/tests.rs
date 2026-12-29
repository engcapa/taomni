use super::*;
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
};

fn hash(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}
fn call(owner: &OrchestrationService, action: Value) -> Result<Value, OrchestrationError> {
    request(
        owner,
        json!({"type":"inbox","generation":"generation-a","action":action}),
    )
}
fn catalog(owner: &OrchestrationService) -> Value {
    call(owner, json!({"type":"sources"})).unwrap()
}
fn source(owner: &OrchestrationService) -> Value {
    let listed = catalog(owner);
    assert_eq!(listed["items"].as_array().unwrap().len(), 1);
    assert_eq!(listed["blocked"], 0);
    listed["items"][0].clone()
}
fn check(owner: &OrchestrationService, before: &Value) -> Result<Value, OrchestrationError> {
    call(
        owner,
        json!({"type":"review","sourceRef":before["sourceRef"],"after":before["headSha256"]}),
    )
}
fn accept(owner: &OrchestrationService, view: &Value) -> Result<Value, OrchestrationError> {
    call(
        owner,
        json!({"type":"apply","sourceRef":view["before"]["sourceRef"],"after":view["before"]["headSha256"],
        "review":view["review"],"confirmed":true}),
    )
}
fn filename(owner: &OrchestrationService, before: &Value) -> PathBuf {
    let index = before["sequence"].as_str().unwrap().parse::<u64>().unwrap() + 1;
    let alias = before["accountAlias"].as_str().unwrap();
    owner
        .data_dir()
        .unwrap()
        .join("billing-inbox")
        .join(format!("claude-code-{alias}-{index:016}.jsonl"))
}
fn header(f: &Fixture, before: &Value, rows: &[String]) -> Value {
    let index = before["sequence"].as_str().unwrap().parse::<u64>().unwrap() + 1;
    json!({"identity":f.identity(),"profileGeneration":"generation-a","sequence":index,
        "previousSha256":before["headSha256"],"issuedAtMs":120+index,
        "statementsSha256":rows.iter().map(|line|hash(line)).collect::<Vec<_>>()})
}
fn write(owner: &OrchestrationService, before: &Value, head: &str, rows: &[String]) -> PathBuf {
    let path = filename(owner, before);
    let folder = path.parent().unwrap();
    if !folder.exists() {
        fs::create_dir(folder).unwrap();
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).unwrap();
    }
    fs::write(&path, format!("{head}\n{}\n", rows.join("\n"))).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    path
}
fn publish(owner: &OrchestrationService, f: &Fixture, before: &Value, rows: &[String]) -> String {
    let raw = f.sign(trust::PAGE_DOMAIN, &header(f, before, rows));
    write(owner, before, &raw, rows);
    raw
}

#[test]
fn r245_inbox_only_advances_an_authenticated_contiguous_page_on_confirmation() {
    let f = Fixture::new();
    let (_dir, owner, id) = service(&f, true);
    let before = source(&owner);
    assert_eq!(before["provider"], "claude-code");
    assert_eq!(before["sequence"], "0");
    assert_eq!(before["headSha256"], "0".repeat(64));
    assert_eq!(check(&owner, &before).unwrap()["status"], "waiting");
    let first = signed(&f, &id, 1, 30, 40);
    let head = publish(&owner, &f, &before, &first);
    let old = snapshot(&owner);
    let view = check(&owner, &before).unwrap();
    assert_eq!(view["before"], before);
    assert_eq!(view["next"]["headSha256"], hash(&head));
    assert_eq!(view["next"]["sequence"], "1");
    assert_eq!(view["next"]["issuedAtMs"], 121);
    assert_eq!(view["summary"]["totals"]["newNano"], "70");
    for text in [
        "verified-a",
        "test-issuer",
        "proof-7",
        "native-two",
        "signatureHex",
        "billing-inbox",
        "session",
    ] {
        assert!(!view.to_string().contains(text));
    }
    assert_eq!(snapshot(&owner), old);
    assert_eq!(source(&owner), before);
    let receipt = accept(&owner, &view).unwrap();
    assert_eq!(receipt["review"], view["review"]);
    assert_eq!(receipt["status"], "applied");
    assert_eq!(receipt["summary"], view["summary"]);
    assert_eq!(snapshot(&owner)["status"]["settledNano"], "70");
    assert!(accept(&owner, &view).is_err());
    assert!(check(&owner, &before).is_err());
    let after = source(&owner);
    assert_eq!(after, view["next"]);
    let profile = owner.data_dir().unwrap().to_owned();
    drop(owner);
    let owner = OrchestrationService::open_persistent(&profile, "generation-a").unwrap();
    assert_eq!(source(&owner), after);
    let correction = sign(&f, &[invoice(&f, &id, true, 2, 15)]);
    let mut gap = after.clone();
    gap["sequence"] = json!("2");
    publish(&owner, &f, &gap, &correction);
    assert_eq!(check(&owner, &after).unwrap()["status"], "waiting");
    publish(&owner, &f, &after, &correction);
    let view = check(&owner, &after).unwrap();
    assert_eq!(view["summary"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(view["summary"]["totals"]["reducedNano"], "25");
    accept(&owner, &view).unwrap();
    assert_eq!(snapshot(&owner)["status"]["settledNano"], "45");
    assert_eq!(source(&owner)["sequence"], "2");
    assert!(check(&owner, &source(&owner)).is_err());
    let next = source(&owner);
    publish(&owner, &f, &next, &correction);
    let replay = check(&owner, &next).unwrap();
    assert_eq!(replay["summary"]["items"][0]["replay"], true);
    accept(&owner, &replay).unwrap();
    assert_eq!(snapshot(&owner)["billing_turn_statements"], 3);
    assert_eq!(source(&owner)["sequence"], "3");
}

#[test]
fn r245_manifest_rejects_forged_order_identity_time_sequence_and_modified_lines() {
    let f = Fixture::new();
    let (_dir, owner, id) = service(&f, true);
    let start = source(&owner);
    let rows = signed(&f, &id, 1, 10, 60);
    let correct = header(&f, &start, &rows);
    let old = snapshot(&owner);
    for (field, value) in [
        ("sequence", json!(0)),
        ("sequence", json!(2)),
        ("sequence", json!(9_007_199_254_740_992u64)),
        ("profileGeneration", json!("changed")),
        ("previousSha256", json!("a".repeat(64))),
        ("issuedAtMs", json!(107)),
        ("issuedAtMs", json!(now_ms() + 60000)),
        ("extra", json!(true)),
        ("statementsSha256", json!([])),
        ("statementsSha256", json!(["z".repeat(64)])),
    ] {
        let mut changed = correct.clone();
        changed[field] = value;
        write(&owner, &start, &f.sign(trust::PAGE_DOMAIN, &changed), &rows);
        assert!(check(&owner, &start).is_err(), "{field}");
    }
    for field in ["account", "provider", "issuer", "proofId", "instance"] {
        let mut altered = correct.clone();
        altered["identity"][field] = json!("other");
        write(&owner, &start, &f.sign(trust::PAGE_DOMAIN, &altered), &rows);
        assert!(check(&owner, &start).is_err(), "{field}");
    }
    for invalid in [
        f.sign(trust::INVOICE_DOMAIN, &correct),
        "{}".into(),
        f.sign(trust::PAGE_DOMAIN, &correct) + "\n",
    ] {
        write(&owner, &start, &invalid, &rows);
        assert!(check(&owner, &start).is_err());
    }
    for wrong in [
        vec![rows[0].clone()],
        vec![rows[1].clone(), rows[0].clone()],
        vec![rows[0].clone(); 3],
        vec![rows[0].clone(), rows[1].clone() + " "],
        vec![rows[0].clone(), "".into()],
    ] {
        write(
            &owner,
            &start,
            &f.sign(trust::PAGE_DOMAIN, &correct),
            &wrong,
        );
        assert!(check(&owner, &start).is_err());
    }
    for wrong in [
        vec![rows[0].clone(), "{}".into()],
        vec![rows[0].clone(); 2],
        vec![rows[0].clone(); 17],
    ] {
        publish(&owner, &f, &start, &wrong);
        assert!(check(&owner, &start).is_err());
    }
    assert_eq!(snapshot(&owner), old);
    assert_eq!(source(&owner), start);
}

#[test]
fn r245_page_rechecks_the_file_cursor_and_budget_and_never_allows_manual_downgrade() {
    let f = Fixture::new();
    let (_dir, owner, id) = service(&f, true);
    let start = source(&owner);
    let rows = signed(&f, &id, 1, 10, 60);
    let original = publish(&owner, &f, &start, &rows);
    let review1 = check(&owner, &start).unwrap();
    let mut changed = header(&f, &start, &rows);
    changed["issuedAtMs"] = json!(130);
    write(&owner, &start, &f.sign(trust::PAGE_DOMAIN, &changed), &rows);
    assert!(accept(&owner, &review1).is_err());
    write(&owner, &start, &original, &rows);
    assert!(accept(&owner, &review1).is_err());
    let view = check(&owner, &start).unwrap();
    assert!(apply(&owner, &rows, &view).is_err());
    let preview = review(&owner, &rows).unwrap();
    let mut fake = view.clone();
    fake["review"] = preview["review"].clone();
    assert!(accept(&owner, &fake).is_err());
    let first = check(&owner, &start).unwrap();
    let second = check(&owner, &start).unwrap();
    assert!(accept(&owner, &first).is_err());
    request(
        &owner,
        json!({"type":"dismiss","generation":"generation-a","review":second["review"]}),
    )
    .unwrap();
    assert!(accept(&owner, &second).is_err());
    let view = check(&owner, &start).unwrap();
    owner
        .store_guard()
        .unwrap()
        .set_budget_policy(SCOPE, 150, Some(200), 112)
        .unwrap();
    let old = snapshot(&owner);
    assert!(accept(&owner, &view).is_err());
    assert_eq!(snapshot(&owner), old);
    assert_eq!(source(&owner), start);
    let view = check(&owner, &start).unwrap();
    owner.store_guard().unwrap().conn.execute_batch(
        "CREATE TRIGGER fail_cursor BEFORE INSERT ON settings WHEN NEW.key GLOB 'billing.inbox.v1.*'
        BEGIN SELECT RAISE(ABORT,'cursor'); END;").unwrap();
    assert!(accept(&owner, &view).is_err());
    assert_eq!(snapshot(&owner), old);
    assert_eq!(source(&owner), start);
    owner.store_guard().unwrap().conn.execute_batch(
        "DROP TRIGGER fail_cursor;CREATE TRIGGER fail_page BEFORE INSERT ON audit_log WHEN NEW.policy='billing.inbox.v1'
        BEGIN SELECT RAISE(ABORT,'audit'); END;").unwrap();
    let view = check(&owner, &start).unwrap();
    assert!(accept(&owner, &view).is_err());
    assert_eq!(snapshot(&owner), old);
    assert_eq!(source(&owner), start);
}

#[test]
fn r245_revoked_authority_vault_or_writer_restart_withdraws_the_exact_page() {
    let f = Fixture::new();
    let (_dir, owner, id) = service(&f, false);
    let source = source(&owner);
    let rows = signed(&f, &id, 1, 10, 60);
    publish(&owner, &f, &source, &rows);
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    let cmd = || {
        serde_json::from_value(
            json!({"type":"inbox","generation":"generation-a","action":{"type":"sources"}}),
        )
        .unwrap()
    };
    assert!(execute(&owner, "detached", epoch, cmd()).is_err());
    for action in [
        json!({"type":"sources","path":"/path"}),
        json!({"type":"review","sourceRef":"a","after":"b","file":"x"}),
    ] {
        assert!(
            serde_json::from_value::<Request>(
                json!({"type":"inbox","generation":"generation-a","action":action})
            )
            .is_err()
        );
    }
    assert!(
        request(
            &owner,
            json!({"type":"inbox","generation":"other","action":{"type":"sources"}})
        )
        .is_err()
    );
    let view = check(&owner, &source).unwrap();
    assert_eq!(view["summary"]["totals"]["held"], 2);
    owner.on_vault_locked(now_ms()).unwrap();
    assert!(call(&owner, json!({"type":"sources"})).is_err());
    owner.on_vault_unlocked();
    assert!(execute(&owner, "main", epoch, cmd()).is_err());
    assert!(accept(&owner, &view).is_err());
    let view = check(&owner, &source).unwrap();
    owner
        .billing_review
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .issued -= 120001;
    assert!(accept(&owner, &view).is_err());
    let view = check(&owner, &source).unwrap();
    assert!(
        call(
            &owner,
            json!({"type":"apply","sourceRef":source["sourceRef"],"after":source["headSha256"],
        "review":view["review"],"confirmed":false})
        )
        .is_err()
    );
    assert!(accept(&owner, &view).is_err());
    let view = check(&owner, &source).unwrap();
    let profile = owner.data_dir().unwrap().to_owned();
    drop(owner);
    let owner = OrchestrationService::open_persistent(&profile, "generation-a").unwrap();
    assert!(accept(&owner, &view).is_err());
    let view = check(&owner, &source).unwrap();
    f.pin(true);
    assert!(accept(&owner, &view).is_err());
    assert_eq!(catalog(&owner)["items"], json!([]));
    assert_eq!(snapshot(&owner)["billing_turn_statements"], 0);
}

#[test]
fn r245_private_inbox_refuses_linked_shared_incomplete_and_oversized_files() {
    let f = Fixture::new();
    let (dir, owner, id) = service(&f, true);
    let start = source(&owner);
    let rows = signed(&f, &id, 1, 10, 60);
    publish(&owner, &f, &start, &rows);
    let file = filename(&owner, &start);
    let folder = file.parent().unwrap();
    let other = dir.path().join("another");
    let raw = fs::read(&file).unwrap();
    for (path, mode, restore) in [(file.as_path(), 0o640, 0o600), (folder, 0o750, 0o700)] {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        assert!(check(&owner, &start).is_err());
        fs::set_permissions(path, fs::Permissions::from_mode(restore)).unwrap();
    }
    fs::hard_link(&file, &other).unwrap();
    assert!(check(&owner, &start).is_err());
    fs::remove_file(&other).unwrap();
    fs::rename(&file, &other).unwrap();
    symlink(&other, &file).unwrap();
    assert!(check(&owner, &start).is_err());
    fs::remove_file(&file).unwrap();
    fs::rename(&other, &file).unwrap();
    fs::rename(folder, &other).unwrap();
    symlink(&other, folder).unwrap();
    assert!(check(&owner, &start).is_err());
    fs::remove_file(folder).unwrap();
    fs::rename(&other, folder).unwrap();
    let review = check(&owner, &start).unwrap();
    fs::write(&file, &raw[..raw.len() - 1]).unwrap();
    assert!(accept(&owner, &review).is_err());
    for bytes in [vec![0xff, b'\n'], vec![0; 153600], Vec::new()] {
        fs::write(&file, bytes).unwrap();
        assert!(check(&owner, &start).is_err());
    }
    assert_eq!(snapshot(&owner)["billing_turn_statements"], 0);
    assert_eq!(source(&owner), start);
}

#[test]
fn r245_corrupt_checkpoint_is_not_a_fresh_feed_and_profile_backups_exclude_it() {
    let f = Fixture::new();
    let (dir, owner, id) = service(&f, true);
    let start = source(&owner);
    let rows = signed(&f, &id, 1, 10, 60);
    publish(&owner, &f, &start, &rows);
    let preview = check(&owner, &start).unwrap();
    accept(&owner, &preview).unwrap();
    let db = dir.path().join("backup.sqlite");
    owner.store_guard().unwrap().backup_to_path(&db).unwrap();
    let verify =
        rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let count: i64 = verify
        .query_row(
            "SELECT count(*) FROM settings WHERE key GLOB 'billing.inbox.v1.*'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    let original = source(&owner);
    owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE settings SET value_json='{}' WHERE key GLOB 'billing.inbox.v1.*'",
            [],
        )
        .unwrap();
    let sources = catalog(&owner);
    assert_eq!(sources["blocked"], 1);
    assert_eq!(sources["items"], json!([]));
    assert!(check(&owner, &start).is_err());
    assert!(check(&owner, &original).is_err());
    assert_eq!(snapshot(&owner)["billing_turn_statements"], 2);
}
