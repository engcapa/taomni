//! Synthetic, private checkout and SQLite fixtures. The only real Git
//! scenarios for this module are explicitly ignored hosted tests.
use super::*;
use crate::orchestration::git_branch_read::retained::IndexGuard;

const KEY: &str = "artifact.retire.v1.index-observation.wt-d-1";
const POLICY: &str = "worktree.staging.observation.v3";

fn extended_bytes(data: &[u8], extra: u16) -> Vec<u8> {
    let mut index = index_bytes(data, false);
    index.truncate(index.len() - 20);
    index[7] = 3;
    index[72] |= 0x40;
    index.splice(74..74, extra.to_be_bytes());
    while !(index.len() - 12).is_multiple_of(8) {
        index.push(0);
    }
    let sum = Sha1::digest(&index);
    index.extend_from_slice(&sum);
    index
}

fn extended(data: &[u8], extra: u16, recorded: bool) -> Fixture {
    let mut f = original();
    private_root(
        &f._temp.path().canonicalize().unwrap(),
        &f.origin.repo.common,
    );
    put(&f, &extended_bytes(data, extra));
    if recorded {
        remember_index(&f);
    }
    held(&mut f);
    f
}
fn subscriber(f: &Fixture) -> String {
    f.owner.subscribe("main").unwrap().subscription_id
}
fn envelope3(sub: &str, action: Value) -> Value {
    json!({"type":"retainedIndexV3","subscriptionId":sub,"action":action})
}
fn check3(f: &Fixture, sub: &str, action: Value) -> Result<Value> {
    f.call("main", envelope3(sub, action))
}
fn inspect3(f: &Fixture, sub: &str) -> Value {
    check3(f, sub, json!({"type":"inspect","worktreeId":ID})).unwrap()
}
fn compare3(f: &Fixture, sub: &str) -> Value {
    let view = inspect3(f, sub);
    assert_eq!(view["status"], "inspection", "{view}");
    assert_eq!(view.as_object().unwrap().len(), 22);
    assert_eq!(view["indexScope"]["format"], 3);
    assert_eq!(view["subscriptionId"], sub);
    let cmd = confirm("compare", &view);
    let result = check3(f, sub, cmd.clone()).unwrap();
    assert_eq!(result["status"], "indexV3Report", "{result}");
    assert_eq!(result["indexScope"], view["indexScope"]);
    assert_eq!(result.as_object().unwrap().len(), 20);
    assert_eq!(result["subscriptionId"], sub);
    assert_eq!(result["quarantined"], true);
    assert_eq!(result["gitStatusChecked"], false);
    assert!(check3(f, sub, cmd).is_err());
    for private in [
        "guide.txt",
        "private reason",
        "sensitive staged contents",
        TREE,
        REFERENCE,
        "checkout",
        "image",
        "semantic",
    ] {
        assert!(!result.to_string().contains(private), "{private}");
    }
    result
}
fn local(f: &Fixture) -> Option<Value> {
    let s = f.owner.store_guard().unwrap();
    read(&s, KEY).unwrap()
}
fn keep(f: &Fixture, sub: &str, result: &Value) -> Value {
    let cmd = confirm("keep", result);
    let receipt = check3(f, sub, cmd.clone()).unwrap();
    assert_eq!(receipt["status"], "indexV3Observed");
    assert_eq!(receipt.as_object().unwrap().len(), 16);
    assert_eq!(receipt["review"], result["review"]);
    assert_eq!(receipt["quarantined"], true);
    assert_eq!(receipt["cleanupPending"], true);
    assert_eq!(receipt["subscriptionId"], sub);
    assert!(check3(f, sub, cmd).is_err());
    receipt
}

#[test]
fn r806_cleanup_header_checks_both_link_directions_and_never_treats_v3_as_an_ordinary_checkout() {
    let f = sample(b"original");
    let inspect = || IndexGuard::inspect(&f.origin.repo.root, &f.origin.checkout);
    let original = inspect().unwrap();
    assert!(!original.hold());
    let file = path(&f);
    fs::write(&file, extended_bytes(b"sensitive staged contents", 0x4000)).unwrap();
    let hidden = inspect().unwrap();
    assert!(hidden.hold());
    assert!(hidden != original);
    let other = file.with_extension("replacement");
    fs::rename(&file, &other).unwrap();
    put(&f, &fs::read(&other).unwrap());
    assert!(inspect().unwrap() != hidden);
    let lock = file.with_extension("lock");
    fs::write(&lock, b"").unwrap();
    assert!(inspect().is_err());
    fs::remove_file(lock).unwrap();
    fs::write(file.with_file_name("gitdir"), "wrong\n").unwrap();
    assert!(inspect().is_err());
    active(&f);
}

#[test]
fn r806_skipped_entry_is_compared_with_real_disk_bytes_and_only_an_observation_can_be_kept() {
    let f = extended(b"sensitive staged contents", 0x4000, true);
    let sub = subscriber(&f);
    let previous = f.state();
    let source = fs::read(path(&f)).unwrap();
    assert_eq!(start(&f)["status"], "protected");
    assert_eq!(view(&f)["status"], "protected");
    assert_eq!(inspect(&f)["status"], "protected");
    let report = compare3(&f, &sub);
    assert_eq!(report["indexScope"]["recorded"], true);
    assert_eq!(report["staging"]["original"], "exact");
    assert_eq!(report["staging"]["staged"], 1);
    assert_eq!(report["staging"]["knownEntriesMatchPublished"], false);
    assert_eq!(report["staging"]["diskMatchesPublished"], true);
    assert_eq!(report["staging"]["coverage"]["skipped"]["contentOnly"], 1);
    assert_eq!(report["staging"]["coverage"]["ordinary"]["contentOnly"], 0);
    assert_eq!(report["observation"], "none");
    assert!(local(&f).is_none());
    assert!(stage(&f, confirm("keep", &report)).is_err());
    assert!(request(&f, confirm("keep", &report)).is_err());
    assert!(call(&f, confirm("keep", &report)).is_err());
    let receipt = keep(&f, &sub, &report);
    let after = compare3(&f, &sub);
    assert_eq!(after["indexScope"]["observedAtMs"], receipt["recordedAtMs"]);
    assert_eq!(after["observation"], "same");
    assert!(after["review"].is_null());
    let private = local(&f).unwrap();
    let record: String = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT result FROM audit_log WHERE policy=?1",
            [POLICY],
            |r| r.get(0),
        )
        .unwrap();
    for value in [record, private.to_string(), receipt.to_string()] {
        for hidden in [
            "guide.txt",
            "sensitive staged contents",
            "private reason",
            BRANCH,
            TREE,
            REFERENCE,
        ] {
            assert!(!value.contains(hidden));
        }
    }
    assert_eq!(fs::read(path(&f)).unwrap(), source);
    assert_eq!(
        fs::read(f.origin.checkout.join("guide.txt")).unwrap(),
        b"original"
    );
    assert_eq!(f.state(), previous);
    assert!(saved(&f).is_none());
    active(&f);
}

#[test]
fn r806_intent_alone_reports_no_staged_file_and_never_invents_an_earlier_witness() {
    for recorded in [false, true] {
        let f = extended(b"", 0x2000, recorded);
        let sub = subscriber(&f);
        let report = compare3(&f, &sub);
        assert_eq!(report["staging"]["staged"], 0);
        assert_eq!(report["staging"]["coverage"]["intentPresent"], 1);
        assert_eq!(report["staging"]["coverage"]["diskOnly"], 0);
        assert_eq!(report["staging"]["coverage"]["intentMissing"], 0);
        assert_eq!(report["staging"]["knownEntriesMatchPublished"], false);
        assert_eq!(
            report["staging"]["original"],
            if recorded { "exact" } else { "unavailable" }
        );
        assert_eq!(report["review"].is_string(), recorded);
        fs::remove_file(f.origin.checkout.join("guide.txt")).unwrap();
        if recorded {
            assert!(check3(&f, &sub, confirm("keep", &report)).is_err());
        }
        let after = compare3(&f, &sub);
        assert_eq!(after["staging"]["coverage"]["intentMissing"], 1);
        assert_eq!(after["staging"]["diskMatchesPublished"], false);
        assert!(after["review"].is_null());
        assert!(local(&f).is_none());
        active(&f);
    }
}

#[test]
fn r806_format_specific_approval_is_held_by_the_original_main_subscriber_and_expires_with_it() {
    let f = extended(b"original", 0x4000, true);
    let owner = subscriber(&f);
    let other = subscriber(&f);
    let first = inspect3(&f, &owner);
    let cmd = confirm("compare", &first);
    assert!(check3(&f, &other, cmd.clone()).is_err());
    assert!(stage(&f, cmd.clone()).is_err());
    assert!(f.call("other", envelope3(&owner, cmd.clone())).is_err());
    let dismiss = json!({"type":"dismiss","review":first["review"]});
    assert!(stage(&f, dismiss.clone()).is_err());
    assert!(check3(&f, &other, dismiss.clone()).is_err());
    assert_eq!(check3(&f, &owner, dismiss).unwrap()["status"], "dismissed");
    assert!(check3(&f, &owner, cmd).is_err());
    let report = compare3(&f, &owner);
    let cmd = confirm("keep", &report);
    assert!(f.owner.unsubscribe(&owner));
    assert!(check3(&f, &owner, cmd.clone()).is_err());
    assert!(check3(&f, &other, cmd).is_err());
    let report = compare3(&f, &other);
    f.set("UPDATE settings SET value_json=json_set(value_json,'$.created',1) WHERE key='artifact.retire.v1.reconcile'");
    assert!(check3(&f, &other, confirm("keep", &report)).is_err());
    assert!(local(&f).is_none());
    let pending = compare3(&f, &other);
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(check3(&f, &other, confirm("keep", &pending)).is_err());
    assert!(local(&f).is_none());
    active(&f);
}

#[test]
fn r806_v3_only_reads_permitted_original_media_and_refuses_unsupported_flags_and_replaced_indices()
{
    for variant in [
        "uncertified",
        "merged",
        "version",
        "index_lock",
        "duplicate",
        "same_bytes",
    ] {
        let f = extended(b"original", 0x4000, true);
        let sub = subscriber(&f);
        let file = path(&f);
        let report = compare3(&f, &sub);
        match variant {
            "uncertified" => fs::write(&file, extended_bytes(b"original", 0x2000)).unwrap(),
            "merged" => fs::write(&file, extended_bytes(b"", 0x6000)).unwrap(),
            "version" => fs::write(&file, index_bytes(b"original", false)).unwrap(),
            "index_lock" => fs::write(file.with_extension("lock"), b"pending").unwrap(),
            "duplicate" => fs::hard_link(&file, file.with_extension("link")).unwrap(),
            _ => {
                fs::rename(&file, file.with_extension("prior")).unwrap();
                put(&f, &extended_bytes(b"original", 0x4000));
            }
        }
        let result = check3(&f, &sub, confirm("keep", &report));
        assert!(result.is_err() || result.unwrap()["status"] == "protected");
        assert!(local(&f).is_none());
        if variant == "same_bytes" {
            let current = compare3(&f, &sub);
            assert_eq!(current["staging"]["original"], "metadata");
            assert!(current["review"].is_null());
        }
        active(&f);
    }
}

#[test]
fn r806_new_flags_changed_raw_checkout_or_transformed_content_never_overwrite_prior_observation() {
    let f = extended(b"original", 0x4000, true);
    let sub = subscriber(&f);
    let original = compare3(&f, &sub);
    assert_eq!(original["staging"]["knownEntriesMatchPublished"], true);
    keep(&f, &sub, &original);
    let saved = local(&f);
    fs::write(f.origin.checkout.join("guide.txt"), b"original\r\n").unwrap();
    let changed = compare3(&f, &sub);
    assert_eq!(changed["observation"], "changed");
    assert_eq!(changed["staging"]["diskMatchesPublished"], false);
    assert_eq!(changed["staging"]["coverage"]["skipped"]["contentOnly"], 1);
    assert!(changed["review"].is_null());
    fs::write(path(&f), extended_bytes(b"", 0x2000)).unwrap();
    let current = compare3(&f, &sub);
    assert_eq!(current["staging"]["original"], "changed");
    assert_eq!(current["observation"], "changed");
    assert_eq!(local(&f), saved);
    active(&f);
}

#[test]
fn r806_rollback_and_strict_readback_reject_missing_or_tampered_v3_proofs() {
    for sql in [
        "DELETE FROM settings WHERE key='artifact.retire.v1.index-observation.wt-d-1'",
        "UPDATE settings SET value_json=json_set(value_json,'$.sample','tampered') WHERE key='artifact.retire.v1.index-observation.wt-d-1'",
        "DELETE FROM audit_log WHERE policy='worktree.staging.observation.v3'",
        "UPDATE audit_log SET actor='desktop:other' WHERE policy='worktree.staging.observation.v3'",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at) SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE policy='worktree.staging.observation.v3'",
        "DELETE FROM settings WHERE key='artifact.retire.v1.index.wt-d-1'",
        "UPDATE audit_log SET decision='other' WHERE policy='worktree.preserved.index.v1'",
    ] {
        let f = extended(b"", 0x2000, true);
        let sub = subscriber(&f);
        let report = compare3(&f, &sub);
        keep(&f, &sub, &report);
        f.set(sql);
        assert_eq!(inspect3(&f, &sub)["status"], "protected");
        active(&f);
    }
    let f = extended(b"", 0x2000, true);
    let sub = subscriber(&f);
    let report = compare3(&f, &sub);
    f.set(
        "CREATE TRIGGER fail_receipt BEFORE INSERT ON audit_log
        WHEN NEW.policy='worktree.staging.observation.v3' BEGIN SELECT RAISE(ABORT,'stop');END;",
    );
    assert!(check3(&f, &sub, confirm("keep", &report)).is_err());
    assert!(local(&f).is_none());
    active(&f);
}

#[test]
fn r806_restart_and_backup_keep_the_observation_local_without_transferring_live_approval() {
    let mut f = extended(b"original", 0x4000, true);
    let profile = f._temp.path().canonicalize().unwrap().join("profile");
    let before = subscriber(&f);
    let first = compare3(&f, &before);
    drop(f.owner);
    f.owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    assert!(check3(&f, &before, confirm("keep", &first)).is_err());
    let next = subscriber(&f);
    let second = compare3(&f, &next);
    keep(&f, &next, &second);
    let key = local(&f);
    let copy = f._temp.path().join("backup.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&copy)
        .unwrap();
    let db = rusqlite::Connection::open(copy).unwrap();
    let (count, detached): (i64, bool) = db
        .query_row(
            "SELECT (SELECT COUNT(*) FROM settings WHERE key LIKE 'artifact.retire.v1.%'),
            json_extract(value_json,'$.detached') FROM settings WHERE key=?1",
            [MARKER],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((count, detached), (0, true));
    let text: String = db
        .query_row("SELECT group_concat(result) FROM audit_log", [], |r| {
            r.get(0)
        })
        .unwrap();
    for marker in [
        before.as_str(),
        next.as_str(),
        first["review"].as_str().unwrap(),
        second["review"].as_str().unwrap(),
        "guide.txt",
        TREE,
        REFERENCE,
    ] {
        assert!(!text.contains(marker));
    }
    drop(f.owner);
    f.owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let current = compare3(&f, &subscriber(&f));
    assert_eq!(current["observation"], "same");
    assert!(current["review"].is_null());
    assert_eq!(local(&f), key);
    active(&f);
}

#[test]
fn r806_checkouts_require_a_local_unbound_human_even_for_legacy_tree_and_index_reviews() {
    let f = sample(b"original");
    let sub = subscriber(&f);
    for kind in [
        "retained",
        "retainedTree",
        "retainedIndex",
        "retainedIndexV3",
        "retainedIndexV4",
    ] {
        let mut op = json!({"type":kind,"action":{"type":"inspect","worktreeId":ID}});
        if matches!(kind, "retainedIndexV3" | "retainedIndexV4") {
            assert!(f.call("main", op.clone()).is_err());
            op["subscriptionId"] = json!(sub);
        }
        for key in ["device", "run", "dispatch", "epoch"] {
            let mut actor = AuthenticatedPrincipal::desktop_human("main", now_ms());
            match key {
                "device" => actor.device_id = Some("remote".into()),
                "run" => actor.run_id = Some(f.run.clone()),
                "dispatch" => actor.dispatch_id = Some("d-1".into()),
                _ => actor.epoch = Some(1),
            }
            let raw =
                json!({"generation":"g","runId":f.run,"command":{"type":"cleanup","operation":op}});
            assert!(
                crate::orchestration::artifact_retirement::execute(
                    &f.owner,
                    &actor,
                    f.owner.vault_epoch(),
                    raw
                )
                .is_err(),
                "{kind} {key}"
            );
        }
    }
    assert!(local(&f).is_none());
    active(&f);
}

#[test]
fn r806_triggered_changes_to_local_or_original_index_evidence_are_rolled_back() {
    for statement in [
        "UPDATE settings SET value_json='{}' WHERE key='artifact.retire.v1.index-observation.wt-d-1'",
        "UPDATE settings SET value_json='{}' WHERE key='artifact.retire.v1.index.wt-d-1'",
        "DELETE FROM audit_log WHERE policy='worktree.preserved.index.v1'",
        "UPDATE audit_log SET decision='other' WHERE policy='worktree.staging.hold.v1'",
        "DELETE FROM settings WHERE key='worktree.cleanup.v1.wt-d-1'",
    ] {
        let f = extended(b"original", 0x4000, true);
        let sub = subscriber(&f);
        let previous = f.state();
        let report = compare3(&f, &sub);
        f.set(&format!(
            "CREATE TRIGGER alter_receipt AFTER INSERT ON audit_log
                WHEN NEW.policy='worktree.staging.observation.v3' BEGIN {statement}; END;"
        ));
        assert!(
            check3(&f, &sub, confirm("keep", &report)).is_err(),
            "{statement}"
        );
        assert!(local(&f).is_none());
        assert_eq!(f.state(), previous);
        assert_eq!(compare3(&f, &sub)["staging"]["original"], "exact");
        active(&f);
    }
}

#[cfg(target_os = "linux")]
#[path = "extended_index_hosted.rs"]
mod hosted_v3;

#[test]
fn r806_rewriting_the_header_to_v2_does_not_clear_a_published_extended_version() {
    let f = extended(b"original", 0x4000, true);
    fs::write(path(&f), index_bytes(b"original", false)).unwrap();
    assert!(
        !IndexGuard::inspect(&f.origin.repo.root, &f.origin.checkout)
            .unwrap()
            .hold()
    );
    // Exercise the state before cleanup marks quarantine, not a retry
    // against the already quarantined review fixture.
    f.set("UPDATE worktrees SET quarantined=0");
    let check = || ledger::requires_hold(&f.owner.store_guard().unwrap(), ID);
    assert!(check().unwrap());
    f.set("DELETE FROM audit_log WHERE policy='worktree.preserved.index.v1'");
    assert!(check().is_err());
    f.set("UPDATE worktrees SET quarantined=1");
    assert!(local(&f).is_none());
    active(&f);
}

#[path = "compressed_index_tests.rs"]
mod compressed;
