use super::*;

#[test]
fn r926_reconciliation_requires_the_original_main_owner_and_rejects_unscoped_actions() {
    let (f, draft) = interrupted(3, "stored", None);
    let sub = account(&f);
    let other = account(&f);
    let foreign = f.owner.subscribe("detached-notes").unwrap().subscription_id;
    let ask = probe(&draft);
    assert!(f.call("other", command(&sub, ask.clone())).is_err());
    assert!(send(&f, &foreign, ask.clone()).is_err());
    assert!(stage(&f, ask.clone()).is_err());
    let scope = metadata(&f, &sub, &draft);
    assert!(send(&f, &other, examine(&scope)).is_err());
    assert!(send(&f, &sub, read_copy(&scope)).is_err());
    for key in ["confirmed", "acknowledgeExisting"] {
        let mut no = examine(&scope);
        no["decision"][key] = json!(false);
        assert!(send(&f, &sub, no).is_err());
    }
    let view = send(&f, &sub, examine(&scope)).unwrap();
    assert!(send(&f, &sub, save_copy(&view)).is_err());
    assert!(send(&f, &other, confirm(&scope, &view)).is_err());
    for key in ["confirmed", "acknowledgePublic", "acknowledgeReceiptOnly"] {
        let mut no = confirm(&scope, &view);
        no["decision"][key] = json!(false);
        assert!(send(&f, &sub, no).is_err());
    }
    for key in [
        "text", "path", "source", "digest", "folder", "file", "output", "side", "retry", "cleanup",
        "mode",
    ] {
        let mut cmd = confirm(&scope, &view);
        cmd["decision"][key] = json!("untrusted");
        assert!(send(&f, &sub, cmd).is_err());
        let mut inspect = ask.clone();
        inspect[key] = json!("untrusted");
        assert!(send(&f, &sub, inspect).is_err());
    }
    let mut stale = confirm(&scope, &view);
    stale["operationId"] = json!(Uuid::new_v4().to_string());
    assert!(send(&f, &sub, stale).is_err());
    let mut stale = confirm(&scope, &view);
    stale["worktreeId"] = json!("other");
    assert!(send(&f, &sub, stale).is_err());
    assert!(record(&f).unwrap()["stored"].is_null());
    active(&f);
}

#[test]
fn r926_discard_supersession_restart_expiry_vault_and_subscription_changes_cancel_the_review() {
    let (f, draft) = interrupted(2, "stored", None);
    let sub = account(&f);
    let scope = metadata(&f, &sub, &draft);
    assert_eq!(
        send(&f, &sub, dismiss(&scope)).unwrap()["status"],
        "dismissed"
    );
    assert!(send(&f, &sub, examine(&scope)).is_err());
    let (scope, view) = checked(&f, &sub, &draft);
    assert!(send(&f, &sub, json!({"type":"dismiss","review":view["review"]})).is_err());
    send(&f, &sub, dismiss(&view)).unwrap();
    assert!(send(&f, &sub, dismiss(&view)).is_err());
    assert!(send(&f, &sub, confirm(&scope, &view)).is_err());
    let (prior, stale) = checked(&f, &sub, &draft);
    let (current, next) = checked(&f, &sub, &draft);
    assert!(send(&f, &sub, dismiss(&stale)).is_err());
    assert!(send(&f, &sub, confirm(&prior, &stale)).is_err());
    f.set(
        "UPDATE settings SET value_json=json_set(value_json,'$.created',1)
           WHERE key='artifact.retire.v1.reconcile'",
    );
    assert!(send(&f, &sub, confirm(&current, &next)).is_err());
    let (a, b) = checked(&f, &sub, &draft);
    assert!(f.owner.unsubscribe(&sub));
    assert!(send(&f, &sub, confirm(&a, &b)).is_err());
    let new = account(&f);
    assert!(send(&f, &new, confirm(&a, &b)).is_err());
    let (a, b) = checked(&f, &new, &draft);
    let f = reopen(f);
    let sub = account(&f);
    assert!(send(&f, &sub, confirm(&a, &b)).is_err());
    let (a, b) = checked(&f, &sub, &draft);
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(send(&f, &sub, confirm(&a, &b)).is_err());
    assert_eq!(fs::read_to_string(destination(&f, &draft)).unwrap(), TEXT);
}

#[test]
fn r926_the_complete_visible_source_and_receipt_comparison_are_bound_to_each_decision() {
    let (f, draft) = interrupted(4, "stored", None);
    let sub = account(&f);
    let pending = record(&f);
    for key in [
        "text",
        "bytes",
        "onlyStaged",
        "inspection",
        "taskId",
        "dispatchId",
        "side",
        "position",
        "flushedAtMs",
        "preservedAtMs",
        "expiresAtMs",
        "format",
        "runId",
        "subscriptionId",
    ] {
        let (scope, view) = checked(&f, &sub, &draft);
        let mut fake = scope.clone();
        let mut shown = view.clone();
        match key {
            "text" => shown[key] = json!("substituted"),
            "bytes" => shown[key] = json!(1),
            "onlyStaged" => shown[key] = json!(false),
            "inspection" => shown[key] = json!(Uuid::new_v4().to_string()),
            _ => fake[key] = json!("substituted"),
        }
        assert!(send(&f, &sub, confirm(&fake, &shown)).is_err(), "{key}");
        assert!(send(&f, &sub, confirm(&scope, &view)).is_err());
        assert_eq!(record(&f), pending);
    }
    active(&f);
}

fn alter(f: &Fixture, file: &Path, case: &str) {
    let dir = file.parent().unwrap();
    match case {
        "same-bytes" => {
            fs::rename(file, f._temp.path().join("old")).unwrap();
            create(file, TEXT.as_bytes(), 0o600);
        }
        "redirect" => {
            let elsewhere = f._temp.path().join("moved");
            fs::rename(file, &elsewhere).unwrap();
            symlink(elsewhere, file).unwrap();
        }
        "alias" => fs::hard_link(file, f._temp.path().join("alias")).unwrap(),
        "parent" => {
            let elsewhere = f._temp.path().join("moved");
            fs::rename(dir, &elsewhere).unwrap();
            symlink(elsewhere, dir).unwrap();
        }
        "file-mode" => private(file, 0o640),
        "dir-mode" => private(dir, 0o750),
        "extra" => create(&dir.join("other"), b"unrelated", 0o600),
        "absent" => fs::rename(file, f._temp.path().join("moved")).unwrap(),
        "touched-dir" => {
            let stamp = std::fs::FileTimes::new().set_modified(std::time::SystemTime::UNIX_EPOCH);
            fs::File::open(dir).unwrap().set_times(stamp).unwrap();
        }
        _ => fs::write(file, b"changed").unwrap(),
    }
}

#[test]
fn r926_destination_replacement_alias_addition_changes_and_absence_never_gain_a_receipt() {
    for case in [
        "same-bytes",
        "redirect",
        "alias",
        "parent",
        "file-mode",
        "dir-mode",
        "extra",
        "absent",
        "touched-dir",
        "changed",
    ] {
        for after in [false, true] {
            let (f, draft) = interrupted(2, "stored", None);
            let sub = account(&f);
            let scope = metadata(&f, &sub, &draft);
            let request = if after {
                let view = send(&f, &sub, examine(&scope)).unwrap();
                confirm(&scope, &view)
            } else {
                examine(&scope)
            };
            let output = destination(&f, &draft);
            let receipt = record(&f);
            alter(&f, &output, case);
            let previous = fs::read(&output).ok();
            assert!(send(&f, &sub, request).is_err(), "{case} {after}");
            assert_eq!(record(&f), receipt);
            assert_eq!(fs::read(&output).ok(), previous);
            active(&f);
        }
    }
}

#[test]
fn r926_previously_verified_destination_still_needs_the_complete_original_site_and_quarantine() {
    for case in [
        "index",
        "object",
        "other",
        "registration",
        "ref",
        "permission",
        "quarantine",
        "disk",
        "lock",
        "evidence",
    ] {
        let (f, draft) = interrupted(3, "stored", Some(b"working"));
        let sub = account(&f);
        let (scope, view) = checked(&f, &sub, &draft);
        let file = destination(&f, &draft);
        let initial = identity(&file);
        let replace = |at: &Path, mode| {
            let bytes = fs::read(at).unwrap();
            fs::rename(at, f._temp.path().join("old")).unwrap();
            create(at, &bytes, mode);
        };
        let object = object_path(&f, TEXT.as_bytes());
        match case {
            "index" => replace(&path(&f), 0o600),
            "object" => replace(&object, 0o400),
            "other" => replace(&f.origin.checkout.join("guide.txt"), 0o600),
            "registration" => replace(&path(&f).with_file_name("HEAD"), 0o600),
            "ref" => replace(&f.origin.repo.common.join(REFERENCE), 0o600),
            "permission" => private(&object, 0o600),
            "quarantine" => f.set("UPDATE worktrees SET quarantined=0"),
            "disk" => fs::write(f.origin.checkout.join(NOTE), b"edited").unwrap(),
            "lock" => create(&path(&f).with_file_name("index.lock"), b"busy", 0o600),
            _ => f.set("DELETE FROM audit_log WHERE policy='worktree.preserved.index.v1'"),
        }
        assert!(send(&f, &sub, confirm(&scope, &view)).is_err(), "{case}");
        assert_eq!(identity(&file), initial);
        assert!(record(&f).unwrap()["stored"].is_null());
    }
}

#[test]
fn r926_lost_duplicated_or_altered_origin_evidence_never_authorizes_recovery() {
    for mutation in [
        "DELETE FROM audit_log WHERE policy='worktree.staged.private.v1' AND decision='authorized'",
        "DELETE FROM audit_log WHERE policy='worktree.staged.private.v1' AND decision='flushed'",
        "UPDATE audit_log SET created_at=1 WHERE policy='worktree.staged.private.v1' AND decision='flushed'",
        "UPDATE audit_log SET actor='desktop:other' WHERE policy='worktree.staged.private.v1'",
        "UPDATE audit_log SET id=(SELECT MAX(id)+1 FROM audit_log)
           WHERE policy='worktree.staged.private.v1' AND decision='authorized'",
        "UPDATE audit_log SET result='invalid' WHERE policy='worktree.staged.private.v1' AND decision='flushed'",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log
          WHERE policy='worktree.staged.private.v1' AND decision='flushed'",
        "DELETE FROM settings WHERE key='artifact.retire.v1.staged-copy.wt-d-1'",
        "UPDATE settings SET value_json=json_remove(value_json,'$.flushed')
           WHERE key='artifact.retire.v1.staged-copy.wt-d-1'",
        "UPDATE settings SET value_json=json_set(value_json,'$.flushed.file.seal',lower(hex(zeroblob(32))))
           WHERE key='artifact.retire.v1.staged-copy.wt-d-1'",
        "UPDATE settings SET value_json=json_set(value_json,'$.flushed.file.directory',lower(hex(zeroblob(32))))
           WHERE key='artifact.retire.v1.staged-copy.wt-d-1'",
    ] {
        let (f, draft) = interrupted(4, "stored", None);
        let sub = account(&f);
        let (scope, view) = checked(&f, &sub, &draft);
        f.set(mutation);
        assert!(send(&f, &sub, confirm(&scope, &view)).is_err());
        assert!(send(&f, &sub, probe(&draft)).is_err());
        assert!(send(&f, &sub, json!({"type":"inspect","worktreeId":ID})).is_err());
        assert_eq!(fs::read_to_string(destination(&f, &draft)).unwrap(), TEXT);
        active(&f);
    }
}

#[test]
fn r926_original_authorization_loss_during_ticket_consumption_rolls_back_every_change() {
    let (f, draft) = interrupted(2, "stored", None);
    let sub = account(&f);
    let (scope, view) = checked(&f, &sub, &draft);
    let original = record(&f);
    let file = destination(&f, &draft);
    let initial = identity(&file);
    f.set(
        "CREATE TRIGGER change_receipt AFTER DELETE ON settings
        WHEN OLD.key='artifact.retire.v1.reconcile'
        BEGIN UPDATE worktrees SET quarantined=0; END",
    );
    assert!(send(&f, &sub, confirm(&scope, &view)).is_err());
    f.set("DROP TRIGGER change_receipt");
    assert_eq!(record(&f), original);
    assert_eq!(identity(&file), initial);
    unknown(&f, &sub, &draft);
    active(&f);
}

#[test]
fn r926_pending_and_reconciled_backups_exclude_original_proofs_text_and_decision_tokens() {
    let (f, draft) = interrupted(2, "stored", None);
    let sub = account(&f);
    let (scope, view) = checked(&f, &sub, &draft);
    let request = confirm(&scope, &view);
    let output = destination(&f, &draft);
    let initial = identity(&output);
    for step in ["pending", "confirmed"] {
        if step == "confirmed" {
            send(&f, &sub, request.clone()).unwrap();
        }
        let copy = f._temp.path().join(format!("snapshot-{step}.db"));
        let row = record(&f).unwrap();
        let audit: String = {
            let db = f.owner.store_guard().unwrap();
            db.backup_to_path(&copy).unwrap();
            db.conn
                .query_row(
                    "SELECT group_concat(result) FROM audit_log WHERE policy=?1",
                    [POLICY],
                    |r| r.get(0),
                )
                .unwrap()
        };
        let snapshot = rusqlite::Connection::open(&copy).unwrap();
        assert_eq!(
            snapshot
                .query_row(
                    "SELECT COUNT(*) FROM settings WHERE key GLOB 'artifact.retire.v1.*'",
                    [],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            0
        );
        let raw = fs::read(&copy).unwrap();
        for hidden in [
            TEXT,
            NOTE,
            scope["review"].as_str().unwrap(),
            view["review"].as_str().unwrap(),
            request["decision"]["displayDigest"].as_str().unwrap(),
            row["flushed"]["file"]["seal"].as_str().unwrap(),
            row["flushed"]["file"]["directory"].as_str().unwrap(),
        ] {
            assert!(!raw.windows(hidden.len()).any(|w| w == hidden.as_bytes()));
            assert!(!audit.contains(hidden));
        }
        assert_eq!(identity(&output), initial);
    }
    f.set(
        "DELETE FROM audit_log WHERE policy='worktree.staged.private.v1' AND decision='reconciled'",
    );
    assert!(send(&f, &sub, json!({"type":"inspect","worktreeId":ID})).is_err());
    active(&f);
}
