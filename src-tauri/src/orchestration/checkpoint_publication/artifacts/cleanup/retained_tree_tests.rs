//! Synthetic metadata and SQLite ledgers only. Real Git runs in hosted CI.
use super::*;

const TREE: &str = "6252e4923f0e750bbcea93ead2d5b5115adade99";
const REFERENCE: &str = "refs/taomni/artifacts/T-1/d-1";

fn original() -> Fixture {
    let mut f = present();
    let path = f.origin.repo.common.join(REFERENCE);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("{TREE}\n")).unwrap();
    let mut intent = f.state();
    let fp = "b".repeat(64);
    intent["fingerprint"] = json!(fp);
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
            f.origin.record(s, ID, &f.raw, false)?;
            s.conn
                .execute(
                    "INSERT INTO worktree_artifacts
            (worktree_id,task_id,dispatch_id,artifact_ref,tree_oid,dirty_preserved,
             preserved_at_ms,completeness,skipped_json,status_fingerprint)
             VALUES(?1,'T-1','d-1',?2,?3,1,4,'complete','[]',?4)",
                    params![ID, REFERENCE, TREE, fp],
                )
                .unwrap();
            let entry = Entry::retained(s, ID)?;
            assert!(Entry::read(s, ID).is_err());
            write(s, &entry.owned_key(), &entry.seal(s, &f.origin.repo)?, 4)
        })
        .unwrap();
    f
}

fn request(f: &Fixture, action: Value) -> Result<Value> {
    f.call("main", json!({"type":"retainedTree","action":action}))
}

fn view(f: &Fixture) -> Value {
    request(f, json!({"type":"inspect","worktreeId":ID})).unwrap()
}

fn check(f: &Fixture) -> Value {
    let owner = view(f);
    assert_eq!(owner["status"], "inspection", "{owner}");
    assert_eq!(owner["gitStatusChecked"], false);
    request(f, confirm("compare", &owner)).unwrap()
}

#[test]
fn r666_only_the_complete_published_tree_can_match_originally_dirty_files_and_keep_a_private_receipt()
 {
    let mut f = original();
    let before = f.state();
    assert_eq!(compare(&f)["status"], "different");
    let pending = view(&f);
    assert_eq!(pending["checkpointAtMs"], 4);
    assert_eq!(pending["gitStatusChecked"], false);
    assert_eq!(pending.as_object().unwrap().len(), 20);
    let data = request(&f, confirm("compare", &pending)).unwrap();
    assert_eq!(data["status"], "matched");
    assert_eq!(data["files"], 1);
    assert_eq!(data["bytes"], 8);
    assert_eq!(data["omittedDirectories"], 0);
    assert_eq!(data["checkpointAtMs"], 4);
    assert_eq!(data["gitStatusChecked"], false);
    assert_eq!(data.as_object().unwrap().len(), 15);
    assert!(saved(&f).is_none());
    let receipt = request(&f, confirm("keep", &data)).unwrap();
    assert_eq!(receipt.as_object().unwrap().len(), 16);
    assert_eq!(receipt["checkpointAtMs"], 4);
    assert_eq!(receipt["gitStatusChecked"], false);
    assert_eq!(receipt["filesChanged"], false);
    assert_eq!(receipt["cleanupPending"], true);
    assert_eq!(receipt["quarantined"], true);
    assert_eq!(receipt["review"], data["review"]);
    assert_eq!(f.state(), before);
    let local = saved(&f).unwrap();
    assert!(!local["checkpoint"]["content"].is_null());
    assert!(local.get("linked").is_none());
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
    for raw in [
        data.to_string(),
        receipt.to_string(),
        local.to_string(),
        audit,
    ] {
        for hidden in [
            "guide.txt",
            "original",
            BRANCH,
            "private reason",
            TREE,
            REFERENCE,
        ] {
            assert!(!raw.contains(hidden), "{hidden}");
        }
    }
    drop(f.owner);
    f.owner = OrchestrationService::open_persistent(
        &f._temp.path().canonicalize().unwrap().join("profile"),
        "g",
    )
    .unwrap();
    let again = check(&f);
    assert_eq!(again["status"], "same");
    assert_eq!(again["previousAtMs"], receipt["recordedAtMs"]);
    assert!(again["review"].is_null());
    assert_eq!(saved(&f), Some(local));
    active(&f);
}

#[test]
fn r666_old_fingerprint_and_link_decisions_never_adopt_an_observation_or_its_confirmation() {
    let f = original();
    let first = inspect(&f);
    assert!(request(&f, confirm("compare", &first)).is_err());
    let tree = view(&f);
    assert!(call(&f, confirm("compare", &tree)).is_err());
    assert!(call(&f, json!({"type":"dismiss","review":tree["review"]})).is_err());
    let data = request(&f, confirm("compare", &tree)).unwrap();
    assert!(call(&f, confirm("keep", &data)).is_err());
    request(&f, confirm("keep", &data)).unwrap();
    assert_eq!(inspect(&f)["status"], "protected");
    assert!(f.item().is_err());
    for target in ["registration", "unregistered"] {
        let action = json!({"type":"inspect","worktreeId":ID});
        let out = f.call("main", json!({"type":target,"action":action}));
        assert!(out.is_err() || out.unwrap()["status"] == "protected");
    }
    assert_eq!(check(&f)["status"], "same");
    active(&f);
}

#[test]
fn r666_missing_seal_partial_wrong_generation_and_foreign_reference_prevent_file_review() {
    let plain = present();
    assert_eq!(view(&plain)["reason"], "unverified");
    for sql in [
        "DELETE FROM settings WHERE key GLOB 'artifact.retire.v1.owned.*'",
        "UPDATE settings SET updated_at=3 WHERE key GLOB 'artifact.retire.v1.owned.*'",
        "UPDATE settings SET value_json='{}' WHERE key GLOB 'artifact.retire.v1.owned.*'",
        "UPDATE worktree_artifacts SET dirty_preserved=0",
        "UPDATE worktree_artifacts SET preserved_at_ms=6",
        "UPDATE worktree_artifacts SET completeness='partial'",
        "UPDATE worktree_artifacts SET skipped_json='[1]'",
        "UPDATE worktree_artifacts SET artifact_ref='refs/heads/other'",
        "UPDATE worktree_artifacts SET status_fingerprint=lower(hex(zeroblob(32)))",
        "UPDATE settings SET value_json=json_set(value_json,'$.generation','other') WHERE key LIKE 'worktree.cleanup.%'",
        "INSERT INTO settings VALUES('artifact.retire.v1.intent.wt-d-1','{}',4)",
    ] {
        let f = original();
        f.set(sql);
        let result = view(&f);
        assert_eq!(result["status"], "protected", "{sql}");
        assert_eq!(result.as_object().unwrap().len(), 5);
        assert!(saved(&f).is_none());
    }
}

#[test]
fn r666_new_or_empty_directories_ignored_looking_files_and_raw_byte_edits_never_authorize_a_baseline()
 {
    for fault in ["empty", "hidden", "changed", "deleted", "extra", "link"] {
        let f = original();
        let root = &f.origin.checkout;
        let file = root.join("guide.txt");
        match fault {
            "empty" => fs::create_dir_all(root.join("empty/inner")).unwrap(),
            "hidden" => fs::write(root.join(".private"), "never list me").unwrap(),
            "changed" => fs::write(file, "modified").unwrap(),
            "deleted" => fs::remove_file(file).unwrap(),
            "extra" => fs::write(root.join("other"), "original").unwrap(),
            "link" => symlink(&file, root.join("linked")).unwrap(),
            _ => unreachable!(),
        }
        let result = check(&f);
        if fault == "link" {
            assert_eq!(result["reason"], "unsafeEntry");
        } else {
            assert_eq!(result["status"], "different", "{fault}");
            assert_eq!(
                result["omittedDirectories"],
                if fault == "empty" { 2 } else { 0 }
            );
        }
        assert!(result["review"].is_null());
        assert!(!result.to_string().contains("private"));
        assert!(saved(&f).is_none());
        active(&f);
    }
}

#[test]
fn r666_approval_and_cancellation_require_the_same_owner_and_unexpired_original_review() {
    let f = original();
    let action = json!({"type":"inspect","worktreeId":ID});
    assert!(
        f.call("other", json!({"type":"retainedTree","action":action}))
            .is_err()
    );
    for field in [
        "ref",
        "tree",
        "treeOid",
        "fingerprint",
        "path",
        "mode",
        "files",
        "ignore",
        "repair",
    ] {
        let mut request_data = action.clone();
        request_data[field] = json!(TREE);
        assert!(request(&f, request_data).is_err());
    }
    for fault in [
        "early", "reject", "dismiss", "vault", "expiry", "ledger", "new",
    ] {
        let current = view(&f);
        let mut cmd = confirm("compare", &current);
        match fault {
           "early"=>cmd["type"]=json!("keep"),
           "reject"=>cmd["confirmed"]=json!(false),
           "dismiss"=>{request(&f,json!({"type":"dismiss","review":current["review"]})).unwrap();},
           "vault"=>{f.owner.on_vault_locked(now_ms()).unwrap();f.owner.on_vault_unlocked();},
           "expiry"=>f.set("UPDATE settings SET value_json=json_set(value_json,'$.created',1) WHERE key='artifact.retire.v1.reconcile'"),
           "ledger"=>f.set("UPDATE tasks SET revision=revision+1"),
           "new"=>{inspect(&f);},
           _=>unreachable!()
        }
        assert!(request(&f, cmd).is_err(), "{fault}");
        assert!(request(&f, confirm("compare", &current)).is_err());
        assert!(saved(&f).is_none());
    }
    active(&f);
}

#[test]
fn r666_packed_original_is_recognized_but_retargeted_symbolic_ambiguous_busy_or_missing_refs_are_protected()
 {
    for fault in [
        "packed", "replaced", "symbolic", "sibling", "lock", "missing", "conflict",
    ] {
        let f = original();
        let path = f.origin.repo.common.join(REFERENCE);
        let packed = f.origin.repo.common.join("packed-refs");
        match fault {
            "packed" => {
                fs::remove_file(&path).unwrap();
                fs::write(packed, format!("{TREE} {REFERENCE}\n")).unwrap();
            }
            "replaced" => fs::write(path, "b".repeat(40)).unwrap(),
            "symbolic" => fs::write(path, format!("ref: refs/heads/{BRANCH}\n")).unwrap(),
            "sibling" => fs::rename(&path, path.with_file_name("D-1")).unwrap(),
            "lock" => fs::write(path.with_extension("lock"), "").unwrap(),
            "missing" => fs::remove_file(path).unwrap(),
            "conflict" => fs::write(packed, format!("{} {REFERENCE}\n", "a".repeat(40))).unwrap(),
            _ => unreachable!(),
        }
        if fault == "packed" {
            assert_eq!(check(&f)["status"], "matched");
        } else {
            let reply = view(&f);
            assert_eq!(reply["status"], "protected", "{fault}");
            assert_eq!(reply.as_object().unwrap().len(), 5);
        }
        assert!(saved(&f).is_none());
        active(&f);
    }
}

#[test]
fn r666_failed_second_read_changed_repository_or_interrupted_audit_never_overwrites_quarantine() {
    for fault in [
        "moved", "body", "intent", "removed", "dismiss", "vault", "ref", "approval", "audit",
    ] {
        let f = original();
        let data = check(&f);
        assert_eq!(data["status"], "matched");
        let guide = f.origin.checkout.join("guide.txt");
        match fault {
            "moved" => {
                fs::rename(&guide, f._temp.path().join("moved")).unwrap();
                fs::write(&guide, "original").unwrap();
            }
            "body" => fs::write(&guide, "modified").unwrap(),
            "intent" => {
                f.set("INSERT INTO settings VALUES('artifact.retire.v1.intent.wt-d-1','{}',4)")
            }
            "removed" => f.set("DELETE FROM worktree_artifacts"),
            "dismiss" => {
                request(&f, json!({"type":"dismiss","review":data["review"]})).unwrap();
            }
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
                f.owner.on_vault_unlocked();
            }
            "ref" => {
                let path = f.origin.repo.common.join(REFERENCE);
                fs::rename(&path, f._temp.path().join("ref")).unwrap();
                fs::write(path, format!("{TREE}\n")).unwrap();
            }
            "approval" => f.set("UPDATE tasks SET revision=revision+1"),
            "audit" => f.set(
                "CREATE TEMP TRIGGER stop_approval BEFORE INSERT ON audit_log
                 WHEN NEW.policy='worktree.retained.v1' BEGIN SELECT RAISE(ABORT,'stop'); END;",
            ),
            _ => unreachable!(),
        }
        let command = confirm("keep", &data);
        assert!(request(&f, command.clone()).is_err(), "{fault}");
        assert!(request(&f, command).is_err());
        assert!(saved(&f).is_none());
        active(&f);
    }
}

#[test]
fn r666_observation_survives_content_or_lock_drift_but_cannot_be_renewed_or_replayed() {
    let f = original();
    let review = check(&f);
    request(&f, confirm("keep", &review)).unwrap();
    assert!(request(&f, confirm("keep", &review)).is_err());
    let kept = saved(&f);
    fs::remove_file(f.origin.repo.common.join("worktrees/d-1/locked")).unwrap();
    assert_eq!(check(&f)["status"], "lockChanged");
    let file = f.origin.checkout.join("guide.txt");
    fs::write(&file, "modified").unwrap();
    assert_eq!(check(&f)["status"], "different");
    fs::rename(&file, f._temp.path().join("older")).unwrap();
    fs::write(&file, "original").unwrap();
    let changed = check(&f);
    assert_eq!(changed["status"], "attributesChanged");
    assert!(changed["review"].is_null());
    assert_eq!(kept, saved(&f));
    active(&f);
}

#[test]
fn r666_a_missing_or_modified_audit_pair_blocks_readback_and_any_new_observation() {
    for sql in [
        "DELETE FROM settings WHERE key GLOB 'artifact.retire.v1.retained.*'",
        "UPDATE settings SET updated_at=4 WHERE key GLOB 'artifact.retire.v1.retained.*'",
        "UPDATE settings SET value_json=json_remove(value_json,'$.checkpoint') WHERE key GLOB 'artifact.retire.v1.retained.*'",
        "UPDATE audit_log SET result='{}' WHERE policy='worktree.retained.v1'",
        "DELETE FROM audit_log WHERE policy='worktree.retained.v1'",
    ] {
        let f = original();
        request(&f, confirm("keep", &check(&f))).unwrap();
        f.set(sql);
        assert_eq!(view(&f)["status"], "protected", "{sql}");
        assert_eq!(inspect(&f)["status"], "protected", "{sql}");
        active(&f);
    }
}

#[test]
fn r666_export_removes_the_tree_observation_and_original_local_authority() {
    let f = original();
    request(&f, confirm("keep", &check(&f))).unwrap();
    let dest = f._temp.path().join("backup/tree.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&dest)
        .unwrap();
    let db = rusqlite::Connection::open(dest).unwrap();
    let pair: (i64, bool) = db
        .query_row(
            "SELECT (SELECT COUNT(*) FROM settings WHERE key GLOB 'artifact.retire.v1.*'),
         json_extract(value_json,'$.detached') FROM settings WHERE key=?1",
            [MARKER],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(pair, (0, true));
    assert_eq!(check(&f)["status"], "same");
    active(&f);
}

#[cfg(target_os = "linux")]
#[path = "retained_tree_hosted.rs"]
mod hosted;

#[path = "retained_index_tests.rs"]
mod staging;
