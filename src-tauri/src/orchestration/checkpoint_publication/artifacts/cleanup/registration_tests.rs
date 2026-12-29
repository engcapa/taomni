//! Metadata and real SQLite only. Actual Git is reserved for the
//! explicitly ignored disposable hosted test.
use super::*;
const SEAL: &str = "artifact.retire.v1.registration.wt-d-1";

fn covered(f: &Fixture) -> PathBuf {
    f._temp.path().join("kept-outside-parent")
}
fn move_out(f: &Fixture) {
    fs::rename(&f.origin.checkout, covered(f)).unwrap();
}
fn missing() -> Fixture {
    let f = present();
    move_out(&f);
    f
}
fn action(op: Value) -> Value {
    json!({"type":"registration","action":op})
}
fn request(f: &Fixture, op: Value) -> Result<Value> {
    f.call("main", action(op))
}
fn view(f: &Fixture) -> Value {
    request(f, json!({"type":"inspect","worktreeId":ID})).unwrap()
}
fn verify(f: &Fixture) -> Value {
    let row = view(f);
    assert_eq!(row["status"], "registrationInspection", "{row}");
    request(f, confirm("verify", &row)).unwrap()
}
fn record(f: &Fixture) -> Value {
    let data = verify(f);
    assert_eq!(data["status"], "registrationReady", "{data}");
    request(f, confirm("record", &data)).unwrap()
}
fn stored(f: &Fixture) -> Option<Value> {
    read(&*f.owner.store_guard().unwrap(), SEAL).unwrap()
}
fn reopen(f: &mut Fixture) {
    let profile = f._temp.path().canonicalize().unwrap().join("profile");
    let old = std::mem::replace(
        &mut f.owner,
        OrchestrationService::open_in_memory("temporary").unwrap(),
    );
    drop(old);
    f.owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
}

#[test]
fn r526_original_registration_is_observed_once_without_claiming_to_have_removed_anything() {
    let mut f = missing();
    let initial = f.state();
    let untouched = fs::read(covered(&f).join("guide.txt")).unwrap();
    assert_eq!(inspect(&f)["reason"], "partial");
    let prior = view(&f);
    assert_eq!(prior["status"], "registrationInspection", "{prior}");
    assert_eq!(prior["gitLocked"], true);
    assert_eq!(prior["branch"], BRANCH);
    assert_eq!(prior["checkout"], f.origin.checkout.to_str().unwrap());
    assert!(prior["retainedAtMs"].is_null());
    assert!(prior["previousAtMs"].is_null());
    let pending = request(&f, confirm("verify", &prior)).unwrap();
    assert_eq!(pending["status"], "registrationReady", "{pending}");
    assert_eq!(pending["inspection"], prior["review"]);
    assert_eq!(pending["expiresAtMs"], prior["expiresAtMs"]);
    assert_ne!(pending["review"], prior["review"]);
    assert!(stored(&f).is_none());
    assert!(request(&f, confirm("record", &prior)).is_err());
    let receipt = request(&f, confirm("record", &pending)).unwrap();
    assert_eq!(receipt["status"], "registrationRecorded");
    assert_eq!(receipt["review"], pending["review"]);
    for yes in [
        "quarantined",
        "cleanupPending",
        "checkoutMissingHere",
        "adminPresent",
        "gitLocked",
    ] {
        assert_eq!(receipt[yes], true);
    }
    assert_eq!(receipt["filesChanged"], false);
    assert!(request(&f, confirm("record", &pending)).is_err());
    assert!(f.item().is_err());
    assert_eq!(
        f.call("main", json!({"type":"list"})).unwrap()["items"][0]["state"],
        "protected"
    );
    assert_eq!(inspect(&f)["reason"], "otherReceipt");
    let first = stored(&f).unwrap();
    let audit: String = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT result FROM audit_log WHERE policy='worktree.registration.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    for raw in [
        audit,
        first.to_string(),
        pending.to_string(),
        receipt.to_string(),
    ] {
        for hidden in [
            BRANCH,
            "refs/heads",
            "private reason",
            "guide.txt",
            "kept-outside-parent",
            &f.origin.head,
            f.origin.repo.root.to_str().unwrap(),
            &f.origin.admin_id,
            &f.origin.object,
        ] {
            assert!(!raw.contains(hidden), "{hidden}");
        }
    }
    reopen(&mut f);
    let again = verify(&f);
    assert_eq!(again["status"], "registrationSame");
    assert_eq!(again["previousAtMs"], receipt["recordedAtMs"]);
    assert!(again["review"].is_null());
    assert_eq!(stored(&f).unwrap(), first);
    assert_eq!(f.state(), initial);
    assert_eq!(fs::read(covered(&f).join("guide.txt")).unwrap(), untouched);
    assert_eq!(
        fs::read(f.origin.repo.common.join("worktrees/d-1/locked")).unwrap(),
        b"private reason"
    );
    active(&f);
}

#[test]
fn r526_scheduling_placeholders_never_replace_the_actual_checkout_owner() {
    // Production dispatches reserve one random worktree slot before
    // provision_attempt creates the separately named wt-<dispatch>.
    for complete in [false, true] {
        let f = fixture(complete);
        f.set("UPDATE dispatches SET worktree_id='wt-reserved-before-provision'");
        let item = f.item().unwrap();
        assert!(
            item.decision()
                == if complete {
                    Choice::CloseReceipt
                } else {
                    Choice::RecordAbsence
                }
        );
        item.receipt.origin.missing().unwrap();
        let commit = Uuid::new_v4().to_string();
        let done = f
            .owner
            .commit(|s| item.commit(s, &commit, now_ms()))
            .unwrap();
        assert_eq!(
            done["status"],
            if complete {
                "receiptClosed"
            } else {
                "absenceRecorded"
            }
        );
        assert_eq!(done["filesChanged"], false);
    }
    let f = present();
    f.set("UPDATE dispatches SET worktree_id='wt-reserved-before-provision'");
    let kept = call(&f, confirm("keep", &compare(&f))).unwrap();
    let baseline = saved(&f).unwrap();
    move_out(&f);
    let inspection = view(&f);
    assert_eq!(inspection["retainedAtMs"], kept["recordedAtMs"]);
    let receipt = record(&f);
    assert_eq!(receipt["retainedAtMs"], kept["recordedAtMs"]);
    assert_eq!(saved(&f), Some(baseline));
    assert_eq!(verify(&f)["status"], "registrationSame");
    active(&f);
    for complete in [false, true] {
        let f = fixture(complete);
        f.set("UPDATE dispatches SET worktree_id='wt-d-1';UPDATE worktrees SET owner_dispatch_id='another'");
        assert!(f.item().is_err());
    }
    let f = missing();
    f.set("UPDATE worktrees SET owner_dispatch_id='another'");
    assert_eq!(view(&f)["status"], "protected");
    assert!(stored(&f).is_none());
}

#[test]
fn r526_separate_tickets_require_the_original_desktop_user_profile_and_unlocked_vault() {
    let f = missing();
    let request_raw = action(json!({"type":"inspect","worktreeId":ID}));
    assert!(f.call("other", request_raw.clone()).is_err());
    for fault in [
        "device",
        "run",
        "dispatch",
        "epoch",
        "subject",
        "audience",
        "generation",
    ] {
        let mut owner = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let mut generation = "g";
        match fault {
            "device" => owner.device_id = None,
            "run" => owner.run_id = Some(f.run.clone()),
            "dispatch" => owner.dispatch_id = Some("d-1".into()),
            "epoch" => owner.epoch = Some(1),
            "subject" => owner.subject = "different".into(),
            "audience" => owner.audience = "other".into(),
            "generation" => generation = "previous",
            _ => unreachable!(),
        }
        assert!(
            crate::orchestration::artifact_retirement::execute(
                &f.owner,
                &owner,
                f.owner.vault_epoch(),
                json!({"generation":generation,"runId":f.run,
                "command":{"type":"cleanup","operation":request_raw}})
            )
            .is_err(),
            "{fault}"
        );
    }
    assert!(
        request(
            &f,
            json!({"type":"inspect","worktreeId":ID,"checkout":"/other"})
        )
        .is_err()
    );
    assert!(request(&f, json!({"type":"remove","worktreeId":ID})).is_err());
    let initial = view(&f);
    assert!(call(&f, confirm("compare", &initial)).is_err());
    assert!(
        f.call("main", json!({"type":"dismiss","review":initial["review"]}))
            .is_err()
    );
    let second = request(&f, confirm("verify", &initial)).unwrap();
    assert!(call(&f, confirm("keep", &second)).is_err());
    assert!(call(&f, json!({"type":"dismiss","review":second["review"]})).is_err());
    request(&f, json!({"type":"dismiss","review":second["review"]})).unwrap();
    assert!(request(&f, confirm("record", &second)).is_err());
    assert!(stored(&f).is_none());
}

#[test]
fn r526_expired_dismissed_replaced_and_wrong_stage_requests_cannot_authorize_a_record() {
    for fault in [
        "time", "cancel", "replace", "retained", "id", "false", "phase", "vault", "restart",
        "slot", "owner",
    ] {
        let mut f = missing();
        let check = verify(&f);
        let mut command = confirm("record", &check);
        match fault{
            "time"=>f.set("UPDATE settings SET value_json=json_set(value_json,'$.created',1) WHERE key='artifact.retire.v1.reconcile'"),
            "cancel"=>{request(&f,json!({"type":"dismiss","review":check["review"]})).unwrap();},
            "replace"=>{view(&f);},
            "retained"=>{inspect(&f);},
            "id"=>command["worktreeId"]=json!("wt-other"),
            "false"=>command["confirmed"]=json!(false),
            "phase"=>command["type"]=json!("verify"),
            "vault"=>{f.owner.on_vault_locked(now_ms()).unwrap(); f.owner.on_vault_unlocked();},
            "restart"=>reopen(&mut f),
            "slot"=>f.set("UPDATE dispatches SET worktree_id='wt-another-reservation'"),
            "owner"=>f.set("UPDATE worktrees SET owner_dispatch_id='replaced'"),
            _=>unreachable!(),
        }
        assert!(request(&f, command).is_err(), "{fault}");
        assert!(request(&f, confirm("record", &check)).is_err(), "{fault}");
        assert!(stored(&f).is_none());
        active(&f);
    }
}

#[test]
fn r526_ledger_conflicts_revocation_dependencies_and_duplicate_claims_never_grant_an_inspection() {
    for sql in [
        "UPDATE dispatches SET slot_held=1",
        "UPDATE dispatches SET environment_id='remote'",
        "UPDATE worktrees SET quarantined=0",
        "UPDATE tasks SET active_dispatch_id='d-1'",
        "UPDATE runs SET coordinator_principal='another'",
        "UPDATE runs SET state='active'",
        "UPDATE settings SET value_json=json_set(value_json,'$.detached',1) WHERE key LIKE 'worktree.cleanup.%'",
        "UPDATE settings SET value_json=json_set(value_json,'$.verifiedAtMs',99) WHERE key LIKE 'artifact.retire.v1.checkout.%'",
        "DELETE FROM settings WHERE key LIKE 'artifact.retire.v1.checkout.%'",
        "INSERT INTO settings(key,value_json,updated_at)
          SELECT 'artifact.retire.v1.checkout.wt-other',value_json,updated_at FROM settings WHERE key LIKE 'artifact.retire.v1.checkout.%'",
        "INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,created_at)
          SELECT 'other',run_id,task_id,repo_root,worktree_path||'2',upper(branch),base_commit,created_at FROM worktrees",
    ]{
        let f=missing();
        f.set(sql);
        if let Ok(view)=request(&f,json!({"type":"inspect","worktreeId":ID})){
            assert_eq!(view["status"],"protected","{sql}");
            assert!(view.get("checkout").is_none());
        }
        assert!(stored(&f).is_none());
    }

    let f = missing();
    f.set(
        "INSERT INTO budget_reservations(scope_key,dispatch_id,turn_id,limit_nano,reserved_nano,state,reset_at_ms,updated_at_ms)
           VALUES('run:x','d-1','turn-1','100','10','unknown',100,5)",
    );
    let blocked = view(&f);
    assert_eq!(blocked["status"], "protected");
    assert_eq!(blocked["reason"], "dependency");
    assert!(blocked.get("checkout").is_none());
    assert!(stored(&f).is_none());
    f.set("UPDATE budget_reservations SET state='released' WHERE dispatch_id='d-1'");
    assert_eq!(view(&f)["status"], "registrationInspection");
    assert!(stored(&f).is_none());
}

#[test]
fn r526_missing_or_duplicate_preservation_proof_does_not_reopen_legacy_decisions() {
    for fault in ["setting", "audit", "tamper", "duplicate"] {
        let f = missing();
        record(&f);
        match fault{
            "setting"=>f.set("DELETE FROM settings WHERE key LIKE 'artifact.retire.v1.registration.%'"),
            "audit"=>f.set("DELETE FROM audit_log WHERE policy='worktree.registration.v1'"),
            "tamper"=>f.set("UPDATE settings SET value_json=json_set(value_json,'$.locked',json('false')) WHERE key LIKE 'artifact.retire.v1.registration.%'"),
            "duplicate"=>f.set("INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE policy='worktree.registration.v1'"),
            _=>unreachable!(),
        }
        assert_eq!(view(&f)["reason"], "unverified", "{fault}");
        assert!(f.item().is_err());
        assert_eq!(
            f.call("main", json!({"type":"list"})).unwrap()["items"][0]["state"],
            "protected"
        );
        active(&f);
    }
}

#[test]
fn r526_audit_failure_rolls_back_the_local_record_and_a_backup_cannot_inherit_authority() {
    let f = missing();
    let first = verify(&f);
    f.set(
        "CREATE TEMP TRIGGER reject_registration BEFORE INSERT ON audit_log
    WHEN NEW.policy='worktree.registration.v1' BEGIN SELECT RAISE(ABORT,'stop'); END;",
    );
    assert!(request(&f, confirm("record", &first)).is_err());
    assert!(stored(&f).is_none());
    assert!(request(&f, confirm("record", &first)).is_err());
    f.set("DROP TRIGGER reject_registration");
    record(&f);
    let copy = f._temp.path().join("backup/history.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&copy)
        .unwrap();
    let db = rusqlite::Connection::open(&copy).unwrap();
    let status: (i64, bool, bool) = db
        .query_row(
            "SELECT (SELECT COUNT(*) FROM settings WHERE key GLOB 'artifact.retire.v1.*'),
          json_extract(value_json,'$.detached'),json_extract(value_json,'$.state')='pending'
          FROM settings WHERE key=?1",
            [MARKER],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(status, (0, true, true));
    assert!(stored(&f).is_some());
    active(&f);
}

#[test]
fn r526_unrelated_archived_run_cannot_query_a_known_registration_or_withdraw_its_review() {
    let f = missing();
    let other = f
        .owner
        .commit(|s| {
            let (run, _) = s.create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: "other".into(),
                    base_ref: "main".into(),
                    objective: "Separate".into(),
                    lead_agent: "Codex".into(),
                    policy_ref: None,
                },
                now_ms(),
            )?;
            s.archive_run(&run, now_ms())?;
            Ok(run)
        })
        .unwrap();
    let foreign = |op: Value| {
        crate::orchestration::artifact_retirement::execute(
            &f.owner,
            &AuthenticatedPrincipal::desktop_human("main", now_ms()),
            f.owner.vault_epoch(),
            json!({"generation":"g","runId":other,"command":{"type":"cleanup","operation":op}}),
        )
    };
    let ticket = verify(&f);
    let cancel = action(json!({"type":"dismiss","review":ticket["review"]}));
    assert!(foreign(cancel).is_err());
    assert!(foreign(action(confirm("record", &ticket))).is_err());
    let receipt = request(&f, confirm("record", &ticket)).unwrap();
    for key in [ID, "wt-nonexistent"] {
        let select = json!({"type":"inspect","worktreeId":key});
        assert!(foreign(action(select.clone())).is_err());
        assert!(foreign(envelope(select)).is_err());
    }
    let checked = verify(&f);
    assert_eq!(checked["previousAtMs"], receipt["recordedAtMs"]);
    assert_eq!(checked["status"], "registrationSame");
    active(&f);
}

#[path = "registration_identity_tests.rs"]
mod checks;
#[cfg(target_os = "linux")]
#[path = "registration_hosted.rs"]
mod hosted;
