use super::*;

#[cfg(unix)]
#[path = "billing_inbox/tests.rs"]
mod inbox_tests;
#[path = "billing_inbox/receive_tests.rs"]
mod receive_tests;
use crate::orchestration::billing_receipts::batch::{COMMAND, Request, execute};

fn service(f: &Fixture, confirmed: bool) -> (tempfile::TempDir, OrchestrationService, String) {
    let dir = tempfile::tempdir().unwrap();
    let owner = OrchestrationService::open_persistent(dir.path(), "generation-a").unwrap();
    let dispatch = owner
        .with_store(|s| {
            let (id, epoch) = seed_session(s, f, true, "session", true);
            if confirmed {
                s.fence_stopped_actor(&id, Some(epoch), &exit(true), 106)
                    .unwrap();
            }
            Ok(id)
        })
        .unwrap();
    (dir, owner, dispatch)
}

fn invoice(f: &Fixture, dispatch: &str, second: bool, revision: i64, amount: u128) -> Value {
    let mut bill = f.invoice(dispatch);
    if second {
        bill["reservationTurnId"] = json!("turn-2");
        bill["nativeTurn"] = json!("native-two");
        bill["receiptId"] = json!("receipt-b");
    }
    bill["grossNano"] = json!(amount.to_string());
    bill["totalNano"] = json!(amount.to_string());
    bill["discountNano"] = json!("0");
    bill["revision"] = json!(revision);
    bill
}

fn sign(f: &Fixture, pair: &[Value]) -> Vec<String> {
    pair.iter()
        .map(|bill| f.sign(trust::INVOICE_DOMAIN, bill))
        .collect()
}

fn signed(f: &Fixture, id: &str, revision: i64, first: u128, second: u128) -> Vec<String> {
    sign(
        f,
        &[
            invoice(f, id, false, revision, first),
            invoice(f, id, true, revision, second),
        ],
    )
}

fn request(owner: &OrchestrationService, command: Value) -> Result<Value, OrchestrationError> {
    execute(
        owner,
        "main",
        owner.capture_request_epoch(COMMAND)?,
        serde_json::from_value(command).unwrap(),
    )
}

fn review(
    owner: &OrchestrationService,
    statements: &[String],
) -> Result<Value, OrchestrationError> {
    request(
        owner,
        json!({"type":"review","generation":"generation-a","statements":statements}),
    )
}

fn apply(
    owner: &OrchestrationService,
    statements: &[String],
    preview: &Value,
) -> Result<Value, OrchestrationError> {
    request(
        owner,
        json!({"type":"apply","generation":"generation-a","statements":statements,
        "confirmed":true,"review":preview["review"]}),
    )
}

fn snapshot(owner: &OrchestrationService) -> Value {
    owner
        .with_store(|s| {
            let mut data = Value::Object(Default::default());
            for table in [
                "billing_turn_statements",
                "fenced_turn_final_costs",
                "model_charge_breaches",
                "events",
                "audit_log",
            ] {
                data[table] = json!(
                    s.conn
                        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r
                            .get::<_, i64>(0))
                        .unwrap()
                );
            }
            data["status"] = json!(s.query_budget_status(SCOPE).unwrap());
            Ok(data)
        })
        .unwrap()
}

#[test]
fn r207_signed_batch_dry_run_and_offsetting_corrections_never_trigger_an_intermediate_alarm() {
    let f = Fixture::new();
    let (_dir, owner, id) = service(&f, true);
    let original = signed(&f, &id, 1, 10, 60);
    let start = snapshot(&owner);
    let first = review(&owner, &original).unwrap();
    assert_eq!(start, snapshot(&owner));
    assert_eq!(first["summary"]["totals"]["newNano"], "70");
    for marker in [
        "signatureHex",
        "proof-7",
        "verified-a",
        "native-two",
        "session",
        "request-two",
        "issuer",
    ] {
        assert!(!first.to_string().contains(marker));
    }
    let receipt = apply(&owner, &original, &first).unwrap();
    assert_eq!(receipt["summary"], first["summary"]);
    assert_eq!(receipt["status"], "applied");
    let state = snapshot(&owner);
    assert_eq!(state["billing_turn_statements"], 2);
    assert_eq!(state["status"]["settledNano"], "70");
    assert_eq!(state["status"]["warned80"], false);
    assert!(apply(&owner, &original, &first).is_err());
    assert_eq!(state, snapshot(&owner));

    let revised = signed(&f, &id, 2, 65, 5);
    let next = review(&owner, &revised).unwrap();
    let sums = &next["summary"]["totals"];
    assert_eq!(sums["addedNano"], "55");
    assert_eq!(sums["reducedNano"], "55");
    assert_eq!(sums["newNano"], "0");
    assert_eq!(sums["held"], 0);
    assert_eq!(state, snapshot(&owner));
    apply(&owner, &revised, &next).unwrap();
    let adjusted = snapshot(&owner);
    assert_eq!(adjusted["status"]["totalCommittedNano"], "70");
    assert_eq!(adjusted["status"]["warned80"], false);
    let repeat = review(&owner, &revised).unwrap();
    assert_eq!(repeat["summary"]["items"][0]["replay"], true);
    apply(&owner, &revised, &repeat).unwrap();
    let same = snapshot(&owner);
    assert_eq!(same["billing_turn_statements"], 4);
    assert_eq!(same["events"], adjusted["events"]);
    assert_eq!(same["status"], adjusted["status"]);
    let higher = signed(&f, &id, 3, 70, 11);
    let preview = review(&owner, &higher).unwrap();
    assert_eq!(snapshot(&owner), same);
    apply(&owner, &higher, &preview).unwrap();
    assert_eq!(snapshot(&owner)["status"]["warned80"], true);
    owner.with_store(|s|{
        let warnings:Vec<String>=s.conn.prepare("SELECT json_extract(projection_json,'$.projectedNano') FROM events WHERE event_type='budget.warning_80'")
            .unwrap().query_map([],|r|r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(warnings,["81"]);
        Ok(())
    }).unwrap();
}

#[test]
fn r207_signed_batch_rejects_duplicate_turns_partial_proofs_and_wrong_groups_without_writes() {
    let f = Fixture::new();
    let (_dir, owner, id) = service(&f, true);
    let raw = signed(&f, &id, 1, 20, 30);
    let before = snapshot(&owner);
    for bad in [
        vec![],
        raw[..1].to_vec(),
        vec![raw[0].clone(); 2],
        vec![raw[0].clone(); 17],
        vec![raw[0].clone(), "invalid".into()],
        vec!["x".repeat(16385); 2],
        vec!["x".repeat(16384); 9],
    ] {
        assert!(review(&owner, &bad).is_err());
        assert_eq!(before, snapshot(&owner));
    }
    for (field, bad) in [
        ("cycleEndMs", json!(201)),
        ("receiptId", json!("receipt-a")),
        ("nativeTurn", json!("native")),
        ("profileGeneration", json!("other")),
        ("reservationTurnId", json!("turn-1")),
        ("subscription", json!({"planId":"new","coveredNano":"0"})),
    ] {
        let mut second = invoice(&f, &id, true, 1, 30);
        second[field] = bad;
        assert!(
            review(
                &owner,
                &[raw[0].clone(), f.sign(trust::INVOICE_DOMAIN, &second)]
            )
            .is_err()
        );
        assert_eq!(before, snapshot(&owner));
    }
    let first = review(&owner, &raw).unwrap();
    let mut switched = raw.clone();
    switched.reverse();
    assert!(apply(&owner, &switched, &first).is_err());
    assert!(apply(&owner, &raw, &first).is_err());
    assert_eq!(before, snapshot(&owner));
    let next = review(&owner, &raw).unwrap();
    owner.with_store(|s|{
        s.conn.execute_batch(
            "CREATE TRIGGER test_reject_batch BEFORE INSERT ON audit_log WHEN NEW.policy='billing.batch.v1'
             BEGIN SELECT RAISE(ABORT,'audit failure'); END;"
        ).unwrap();
        Ok(())
    }).unwrap();
    assert!(apply(&owner, &raw, &next).is_err());
    assert_eq!(before, snapshot(&owner));
}

#[test]
fn r207_signed_batch_requires_the_original_main_window_review_and_vault_epoch() {
    let f = Fixture::new();
    let (_dir, owner, id) = service(&f, true);
    let raw = signed(&f, &id, 1, 10, 20);
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    let cmd = || Request::Review {
        generation: "generation-a".into(),
        statements: raw.clone(),
    };
    assert!(execute(&owner, "detached", epoch, cmd()).is_err());
    assert!(
        request(
            &owner,
            json!({"type":"review","generation":"different","statements":raw})
        )
        .is_err()
    );
    let first = review(&owner, &raw).unwrap();
    let second = review(&owner, &raw).unwrap();
    assert!(apply(&owner, &raw, &first).is_err());
    let cancel = json!({"type":"dismiss","generation":"generation-a","review":second["review"]});
    assert_eq!(
        request(&owner, cancel.clone()).unwrap()["status"],
        "dismissed"
    );
    assert!(request(&owner, cancel).is_err());
    assert!(apply(&owner, &raw, &second).is_err());
    let now = review(&owner, &raw).unwrap();
    assert!(
        request(
            &owner,
            json!({"type":"apply","generation":"generation-a","statements":raw,
        "confirmed":false,"review":now["review"]})
        )
        .is_err()
    );
    assert!(apply(&owner, &raw, &now).is_err());
    let expired = review(&owner, &raw).unwrap();
    owner
        .billing_review
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .issued -= 120_001;
    assert!(apply(&owner, &raw, &expired).is_err());
    let stale = review(&owner, &raw).unwrap();
    owner.on_vault_locked(now_ms()).unwrap();
    assert!(review(&owner, &raw).is_err());
    owner.on_vault_unlocked();
    assert!(execute(&owner, "main", epoch, cmd()).is_err());
    assert!(apply(&owner, &raw, &stale).is_err());
    let valid = review(&owner, &raw).unwrap();
    f.pin(true);
    assert!(apply(&owner, &raw, &valid).is_err());
    assert_eq!(snapshot(&owner)["billing_turn_statements"], 0);
}

#[test]
fn r207_signed_batch_rechecks_previous_revisions_and_denies_stale_budget_reviews() {
    let f = Fixture::new();
    let (_dir, owner, id) = service(&f, true);
    let raw = signed(&f, &id, 2, 20, 40);
    let view = review(&owner, &raw).unwrap();
    let previous = signed(&f, &id, 1, 19, 40);
    owner
        .with_store(|s| {
            s.import_statement(
                &AuthenticatedPrincipal::desktop_human("main", 110),
                &json!({"statement":previous[0]}),
                false,
                110,
            )
            .unwrap();
            Ok(())
        })
        .unwrap();
    let prior = snapshot(&owner);
    assert!(apply(&owner, &raw, &view).is_err());
    assert_eq!(snapshot(&owner), prior);
    let new = review(&owner, &raw).unwrap();
    assert_eq!(new["summary"]["totals"]["addedNano"], "1");
    assert_eq!(new["summary"]["totals"]["newNano"], "40");
    owner
        .with_store(|s| {
            s.set_budget_policy(SCOPE, 150, Some(200), 112).unwrap();
            Ok(())
        })
        .unwrap();
    let changed = snapshot(&owner);
    assert!(apply(&owner, &raw, &new).is_err());
    assert_eq!(snapshot(&owner), changed);
    let preview = review(&owner, &raw).unwrap();
    apply(&owner, &raw, &preview).unwrap();
    assert_eq!(snapshot(&owner)["status"]["settledNano"], "60");
    let old_mix = vec![previous[0].clone(), raw[1].clone()];
    assert!(review(&owner, &old_mix).is_err());
}

#[test]
fn r207_batch_retains_foreign_subscription_holds_before_confirmed_exit() {
    let f = Fixture::new();
    let (_dir, owner, id) = service(&f, false);
    let mut bills = vec![
        invoice(&f, &id, false, 1, 10),
        invoice(&f, &id, true, 1, 12),
    ];
    for item in &mut bills {
        item["currency"] = json!("EUR");
        let net = item["totalNano"].as_str().unwrap().parse::<u64>().unwrap();
        item["grossNano"] = json!((net + 5).to_string());
        item["subscription"] = json!({"planId":"monthly","coveredNano":"5"});
        item["usdSettlement"] = json!({
            "quote":{"quoteId":"FX","effectiveAtMs":101,"usdNumerator":"11","sourceDenominator":"10"},
            "grossNano":((net+5)*11).div_ceil(10).to_string(),"totalNano":(net*11).div_ceil(10).to_string()
        });
    }
    let raw = sign(&f, &bills);
    let preview = review(&owner, &raw).unwrap();
    assert_eq!(preview["summary"]["totals"]["totalNano"], "22");
    assert_eq!(preview["summary"]["totals"]["budgetNano"], "25");
    assert_eq!(preview["summary"]["totals"]["held"], 2);
    let receipt = apply(&owner, &raw, &preview).unwrap();
    assert_eq!(receipt["summary"]["planId"], "monthly");
    assert_eq!(snapshot(&owner)["status"]["unknownNano"], "40");
    owner
        .with_store(|s| {
            let epoch: i64 = s
                .conn
                .query_row("SELECT epoch FROM dispatches WHERE id=?1", [&id], |r| {
                    r.get(0)
                })
                .unwrap();
            s.fence_stopped_actor(&id, Some(epoch), &exit(true), 120)
                .unwrap();
            Ok(())
        })
        .unwrap();
    assert_eq!(snapshot(&owner)["status"]["settledNano"], "25");
}

#[test]
fn r207_corrections_across_two_dispatches_share_one_threshold_and_do_not_restore_approval() {
    let dir = tempfile::tempdir().unwrap();
    let f = Fixture::new();
    let open = || OrchestrationService::open_persistent(dir.path(), "generation-a").unwrap();
    let owner = open();
    let setup = |session: &str, amount: u128, receipt: &str| {
        owner
            .with_store(|s| {
                let (id, epoch) = seed_session(s, &f, true, session, false);
                s.fence_stopped_actor(&id, Some(epoch), &exit(true), 106)
                    .unwrap();
                let mut bill = invoice(&f, &id, false, 1, amount);
                bill["nativeSession"] = json!(session);
                bill["receiptId"] = json!(receipt);
                s.import_statement(
                    &AuthenticatedPrincipal::desktop_human("main", 110),
                    &json!({"statement":f.sign(trust::INVOICE_DOMAIN,&bill)}),
                    false,
                    110,
                )
                .unwrap();
                Ok(bill)
            })
            .unwrap()
    };
    let mut bills = vec![
        setup("private-first", 10, "first"),
        setup("private-second", 60, "second"),
    ];
    let observer = OrchestrationService::open_read_only(dir.path(), "generation-a").unwrap();
    for (bill, next) in bills.iter_mut().zip(["60", "10"]) {
        bill["revision"] = json!(2);
        bill["grossNano"] = json!(next);
        bill["totalNano"] = json!(next);
    }
    let input = sign(&f, &bills);
    assert!(review(&observer, &input).is_err());
    drop(observer);
    let pending = review(&owner, &input).unwrap();
    drop(owner);
    let owner = open();
    assert!(apply(&owner, &input, &pending).is_err());
    let preview = review(&owner, &input).unwrap();
    let receipt = apply(&owner, &input, &preview).unwrap();
    assert_eq!(receipt["summary"]["totals"]["addedNano"], "50");
    assert_eq!(receipt["summary"]["totals"]["reducedNano"], "50");
    assert_eq!(snapshot(&owner)["status"]["warned80"], false);
    drop(owner);
    let current = open();
    assert_eq!(snapshot(&current)["status"]["settledNano"], "70");
    assert_eq!(snapshot(&current)["billing_turn_statements"], 4);
}

#[path = "billing_inbox/hosted.rs"]
mod hosted;
