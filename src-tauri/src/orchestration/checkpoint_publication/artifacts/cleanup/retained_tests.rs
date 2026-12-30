//! Actual private metadata and ledger fixtures. No external program.
use super::*;
use crate::orchestration::git_branch_read::retained::{Anchor, Issue, MAX_BYTES, MAX_ENTRIES};
use std::os::unix::fs::symlink;
const SAVED: &str = "artifact.retire.v1.retained.wt-d-1";

fn present() -> Fixture {
    let mut f = fixture(false);
    let o = &mut f.origin;
    fs::create_dir(&o.checkout).unwrap();
    let admin = o.repo.common.join("worktrees/d-1");
    let head = o.repo.common.join("refs/heads").join(BRANCH);
    fs::create_dir_all(&admin).unwrap();
    fs::write(o.repo.common.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::create_dir_all(head.parent().unwrap()).unwrap();
    fs::write(&head, format!("{}\n", o.head)).unwrap();
    fs::write(
        o.checkout.join(".git"),
        format!("gitdir: {}\n", admin.display()),
    )
    .unwrap();
    fs::write(
        admin.join("gitdir"),
        format!("{}/.git\n", o.checkout.display()),
    )
    .unwrap();
    fs::write(admin.join("commondir"), "../..\n").unwrap();
    fs::write(admin.join("HEAD"), format!("ref: refs/heads/{BRANCH}\n")).unwrap();
    fs::write(admin.join("locked"), "private reason").unwrap();
    fs::write(o.checkout.join("guide.txt"), b"original").unwrap();
    o.object = directory_id(&o.checkout).unwrap();
    o.admin_id = directory_id(&admin).unwrap();
    let mut digest = Sha256::new();
    digest.update(o.head.as_bytes());
    digest.update(b"\0\0guide.txt:");
    digest.update(8u64.to_le_bytes());
    digest.update(b":");
    digest.update(hex::encode(Sha256::digest(b"original")));
    digest.update(b"\n");
    let mut intent: Value = serde_json::from_str(&f.raw).unwrap();
    intent["fingerprint"] = json!(hex::encode(digest.finalize()));
    f.raw = intent.to_string();
    f.owner
        .commit(|s| {
            Origin::forget(s, ID)?;
            s.conn
                .execute(
                    "UPDATE settings SET value_json=?1 WHERE key=?2",
                    params![f.raw, MARKER],
                )
                .unwrap();
            s.conn
                .execute("UPDATE worktrees SET quarantined=1 WHERE id=?1", [ID])
                .unwrap();
            o.record(s, ID, &f.raw, false)
        })
        .unwrap();
    f
}

fn envelope(action: Value) -> Value {
    json!({"type":"retained","action":action})
}
fn call(f: &Fixture, action: Value) -> Result<Value> {
    f.call("main", envelope(action))
}
fn inspect(f: &Fixture) -> Value {
    call(f, json!({"type":"inspect","worktreeId":ID})).unwrap()
}
fn confirm(phase: &str, view: &Value) -> Value {
    json!({"type":phase,"worktreeId":ID,"review":view["review"],"confirmed":true})
}
fn compare(f: &Fixture) -> Value {
    let check = inspect(f);
    assert_eq!(check["status"], "inspection", "{check}");
    call(f, confirm("compare", &check)).unwrap()
}
fn saved(f: &Fixture) -> Option<Value> {
    let s = f.owner.store_guard().unwrap();
    read(&s, SAVED).unwrap()
}
fn active(f: &Fixture) {
    let marker = f.state();
    assert_eq!(marker["state"], "pending");
    let s = f.owner.store_guard().unwrap();
    assert!(
        s.conn
            .query_row("SELECT quarantined FROM worktrees WHERE id=?1", [ID], |r| r
                .get::<_, bool>(0))
            .unwrap()
    );
    assert!(read(&s, &format!("{OBSERVED}{ID}")).unwrap().is_none());
}

#[test]
fn r481_two_decisions_keep_the_original_locked_checkout_and_only_the_local_receipt() {
    let mut f = present();
    let profile = f._temp.path().canonicalize().unwrap().join("profile");
    let before = f.state();
    let pending = inspect(&f);
    assert_eq!(pending["quarantined"], true);
    assert_eq!(pending["gitLocked"], true);
    assert_eq!(pending["head"], f.origin.head);
    assert_eq!(pending["branch"], BRANCH);
    assert_eq!(pending["limitEntries"], 128);
    assert_eq!(pending["limitBytes"], 16 * 1024 * 1024);
    assert!(pending["previousAtMs"].is_null());
    assert!(!pending.to_string().contains("private reason"));
    assert!(saved(&f).is_none());
    let measured = call(&f, confirm("compare", &pending)).unwrap();
    assert_eq!(measured["status"], "matched");
    assert_eq!(measured["inspection"], pending["review"]);
    assert_eq!(measured["expiresAtMs"], pending["expiresAtMs"]);
    assert_ne!(measured["review"], pending["review"]);
    assert_eq!(measured["files"], 1);
    assert_eq!(measured["bytes"], 8);
    assert!(saved(&f).is_none());
    assert!(call(&f, confirm("keep", &pending)).is_err());
    let receipt = call(&f, confirm("keep", &measured)).unwrap();
    assert_eq!(receipt["status"], "kept");
    assert_eq!(receipt["filesChanged"], false);
    assert_eq!(receipt["cleanupPending"], true);
    assert_eq!(receipt["quarantined"], true);
    assert_eq!(f.state(), before);
    assert!(call(&f, confirm("keep", &measured)).is_err());
    assert!(f.item().is_err());
    assert_eq!(
        f.call("main", json!({"type":"list"})).unwrap()["items"][0]["state"],
        "protected"
    );
    let original = saved(&f).unwrap();
    let audit: String = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT result FROM audit_log WHERE policy='worktree.retained.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let log: Value = serde_json::from_str(&audit).unwrap();
    assert_eq!(log["receipt"]["review"], receipt["review"]);
    for raw in [
        measured.to_string(),
        receipt.to_string(),
        original.to_string(),
        audit,
    ] {
        for secret in [
            "guide.txt",
            "private reason",
            "original",
            "refs/heads",
            &f.origin.head,
            BRANCH,
        ] {
            assert!(!raw.contains(secret), "{secret}");
        }
    }
    drop(f.owner);
    f.owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let rechecked = compare(&f);
    assert_eq!(rechecked["status"], "same");
    assert_eq!(rechecked["previousAtMs"], receipt["recordedAtMs"]);
    assert!(rechecked["review"].is_null());
    assert_eq!(saved(&f).unwrap(), original);
    active(&f);
    assert_eq!(
        fs::read(f.origin.checkout.join("guide.txt")).unwrap(),
        b"original"
    );
    assert_eq!(
        fs::read_to_string(f.origin.repo.common.join("worktrees/d-1/locked")).unwrap(),
        "private reason"
    );
}

#[test]
fn r481_changed_bytes_same_length_and_recreated_files_cannot_replace_the_first_baseline() {
    let f = present();
    call(&f, confirm("keep", &compare(&f))).unwrap();
    let first = saved(&f);
    let file = f.origin.checkout.join("guide.txt");
    fs::write(&file, b"modified").unwrap();
    let different = compare(&f);
    assert_eq!(different["status"], "different");
    assert_eq!(different["bytes"], 8);
    assert!(different["review"].is_null());
    fs::rename(&file, f._temp.path().join("elsewhere")).unwrap();
    fs::write(&file, b"original").unwrap();
    let replaced = compare(&f);
    assert_eq!(replaced["status"], "attributesChanged");
    assert!(replaced["review"].is_null());
    assert_eq!(first, saved(&f));
    active(&f);
}

#[test]
fn r481_legacy_detached_uncertain_or_successful_removals_cannot_adopt_files() {
    for (sql, reason) in [
        (
            "DELETE FROM settings WHERE key LIKE 'artifact.retire.v1.checkout.%'",
            "noOrigin",
        ),
        (
            "UPDATE settings SET value_json=json_set(value_json,'$.detached',1) WHERE key LIKE 'worktree.cleanup.%'",
            "detached",
        ),
        ("UPDATE worktrees SET branch='taomni/other'", "unverified"),
        ("UPDATE worktrees SET quarantined=0", "notQuarantined"),
        (
            "UPDATE settings SET value_json=json_set(value_json,'$.state','removed') WHERE key LIKE 'worktree.cleanup.%'",
            "otherReceipt",
        ),
        (
            "UPDATE settings SET value_json=json_set(value_json,'$.verifiedAtMs',99) WHERE key LIKE 'artifact.retire.v1.checkout.%'",
            "otherReceipt",
        ),
        ("UPDATE dispatches SET slot_held=1", "dependency"),
        ("UPDATE dispatches SET environment_id='other'", "dependency"),
        ("UPDATE tasks SET active_dispatch_id='d-1'", "dependency"),
        (
            "UPDATE settings SET value_json='broken' WHERE key LIKE 'worktree.cleanup.%'",
            "noOrigin",
        ),
    ] {
        let f = present();
        f.set(sql);
        let denied = inspect(&f);
        assert_eq!(denied["reason"], reason, "{sql}");
        assert_eq!(denied["status"], "protected");
        assert_eq!(denied.as_object().unwrap().len(), 5);
        assert!(saved(&f).is_none());
    }
}

#[test]
fn r481_refuses_foreign_windows_scope_mixing_expired_reviews_and_unconfirmed_scans() {
    let f = present();
    let operation = envelope(json!({"type":"inspect","worktreeId":ID}));
    assert!(f.call("other", operation.clone()).is_err());
    let mut principal = AuthenticatedPrincipal::desktop_human("main", now_ms());
    principal.device_id = None;
    assert!(
        crate::orchestration::artifact_retirement::execute(
            &f.owner,
            &principal,
            f.owner.vault_epoch(),
            json!({"generation":"g","runId":f.run,
            "command":{"type":"cleanup","operation":operation}})
        )
        .is_err()
    );
    assert!(call(&f, json!({"type":"inspect","worktreeId":ID,"path":"/tmp"})).is_err());
    for fault in [
        "phase", "id", "false", "time", "replace", "dismiss", "vault", "old",
    ] {
        let review = inspect(&f);
        let mut request = confirm("compare", &review);
        match fault {
            "phase"=>request["type"]=json!("keep"),
            "id"=>request["worktreeId"]=json!("wt-other"),
            "false"=>request["confirmed"]=json!(false),
            "time"=>f.set("UPDATE settings SET value_json=json_set(value_json,'$.created',1) WHERE key='artifact.retire.v1.reconcile'"),
            "replace"=>{inspect(&f);},
            "dismiss"=>{call(&f,json!({"type":"dismiss","review":review["review"]})).unwrap();},
            "vault"=>{f.owner.on_vault_locked(now_ms()).unwrap();f.owner.on_vault_unlocked();},
            "old"=>{
                assert!(f.call("main",json!({"type":"apply","worktreeId":ID,"decision":"recordAbsence",
                    "review":review["review"],"confirmed":true})).is_err());
                call(&f,json!({"type":"dismiss","review":review["review"]})).unwrap();
            }
            _=>unreachable!()
        }
        assert!(call(&f, request).is_err(), "{fault}");
        assert!(call(&f, confirm("compare", &review)).is_err());
    }
    assert!(saved(&f).is_none());
    active(&f);
}

#[test]
fn r481_confirm_rechecks_objects_final_bytes_and_audit_in_one_protected_decision() {
    for fault in [
        "write", "replace", "vault", "move", "approval", "audit", "reopen", "dismiss", "lock",
    ] {
        let mut f = present();
        let review = compare(&f);
        assert_eq!(review["status"], "matched");
        let file = f.origin.checkout.join("guide.txt");
        match fault {
            "write" => fs::write(file, b"modified").unwrap(),
            "replace" => {
                fs::rename(&file, f._temp.path().join("old")).unwrap();
                fs::write(file, b"original").unwrap();
            }
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
                f.owner.on_vault_unlocked();
            }
            "move" => fs::rename(&f.origin.checkout, f._temp.path().join("old")).unwrap(),
            "approval" => f.set("UPDATE tasks SET revision=revision+1"),
            "audit" => f.set(
                "CREATE TEMP TRIGGER stop_audit BEFORE INSERT ON audit_log
                WHEN NEW.policy='worktree.retained.v1' BEGIN SELECT RAISE(ABORT,'stop'); END;",
            ),
            "reopen" => {
                let profile = f._temp.path().canonicalize().unwrap().join("profile");
                drop(f.owner);
                f.owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
                let store = f.owner.store_guard().unwrap();
                assert!(read(&store, TICKET).unwrap().is_none());
            }
            "dismiss" => {
                call(&f, json!({"type":"dismiss","review":review["review"]})).unwrap();
            }
            "lock" => fs::remove_file(f.origin.repo.common.join("worktrees/d-1/locked")).unwrap(),
            _ => unreachable!(),
        }
        let result = call(&f, confirm("keep", &review));
        assert!(!result.is_ok_and(|v| v["status"] == "kept"), "{fault}");
        assert!(call(&f, confirm("keep", &review)).is_err());
        assert!(saved(&f).is_none());
        active(&f);
    }
}

#[test]
fn r481_missing_or_damaged_pair_never_restores_authority_to_overwrite_the_measurement() {
    for fault in ["audit", "record", "stamp", "duplicate"] {
        let f = present();
        call(&f, confirm("keep", &compare(&f))).unwrap();
        match fault {
            "audit"=>f.set("DELETE FROM audit_log WHERE policy='worktree.retained.v1'"),
            "record"=>f.set("DELETE FROM settings WHERE key LIKE 'artifact.retire.v1.retained.%'"),
            "stamp"=>f.set("UPDATE settings SET value_json=json_set(value_json,'$.files',4) WHERE key LIKE 'artifact.retire.v1.retained.%'"),
            "duplicate"=>f.set("INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE policy='worktree.retained.v1'"),
            _=>unreachable!()
        }
        assert_eq!(inspect(&f)["reason"], "unverified", "{fault}");
        active(&f);
    }
}

#[cfg(target_os = "linux")]
#[path = "retained_hosted.rs"]
mod hosted;
#[path = "retained_identity_tests.rs"]
mod identity_checks;
#[path = "registration_tests.rs"]
mod registration_tests;

#[test]
fn r481_backups_strip_the_source_review_and_measurement_but_leave_the_original_intent_detached() {
    let f = present();
    call(&f, confirm("keep", &compare(&f))).unwrap();
    let original = saved(&f).unwrap();
    let pending = inspect(&f);
    let path = f._temp.path().join("backups/review.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&path)
        .unwrap();
    let copy = rusqlite::Connection::open(&path).unwrap();
    let flags: (i64, bool, bool) = copy
        .query_row(
            "SELECT (SELECT count(*) FROM settings WHERE key GLOB 'artifact.retire.v1.*'),
         json_extract(value_json,'$.detached'), json_extract(value_json,'$.state')='pending'
         FROM settings WHERE key=?1",
            [MARKER],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(flags, (0, true, true));
    assert_eq!(saved(&f), Some(original));
    assert_eq!(
        call(&f, confirm("compare", &pending)).unwrap()["status"],
        "same"
    );
    active(&f);
}

#[path = "unregistered_tests.rs"]
mod unregistered;

#[path = "retained_tree_tests.rs"]
mod tree;
