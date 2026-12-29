use super::*;
use crate::orchestration::{
    billing_receipts::entitlement::{COMMAND, Request, execute},
    store::schema::{ORCHESTRATION_SCHEMA_VERSION, initialize_connection},
};

fn setup(f: &Fixture, confirmed: bool) -> (tempfile::TempDir, OrchestrationService, String) {
    setup_with_policy(f, confirmed, None)
}

fn setup_with_policy(
    f: &Fixture,
    confirmed: bool,
    scope: Option<&str>,
) -> (tempfile::TempDir, OrchestrationService, String) {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap().join("profile");
    crate::orchestration::store::snapshot::Directory::create(&root).unwrap();
    let owner = OrchestrationService::open_persistent(&root, "generation-a").unwrap();
    let dispatch = owner
        .with_store(|s| {
            if let Some(scope) = scope {
                s.set_budget_policy(scope, 100, None, 101).unwrap();
            }
            let (id, epoch) = seeded(s, f, true);
            s.fence_stopped_actor(&id, Some(epoch), &exit(confirmed), 106)
                .unwrap();
            Ok(id)
        })
        .unwrap();
    (folder, owner, dispatch)
}

fn report(f: &Fixture, dispatch: &str) -> Value {
    json!({"identity":f.identity(),"profileGeneration":"generation-a","dispatchId":dispatch,
        "reportId":"report-1","planId":"monthly","revision":1,"currency":"USD",
        "cycleStartMs":100,"cycleEndMs":200,"observedAtMs":107,"issuedAtMs":109,
        "grantedNano":"100","usedNano":"6","remainingNano":"94"})
}

fn request(action: Value) -> Request {
    serde_json::from_value(json!({"generation":"generation-a","action":action})).unwrap()
}
fn call(owner: &OrchestrationService, action: Value) -> Result<Value, OrchestrationError> {
    let response = execute(
        owner,
        "main",
        owner.capture_request_epoch(COMMAND)?,
        request(action),
    )?;
    assert_eq!(response["generation"], "generation-a");
    Ok(response["result"].clone())
}
fn review(
    owner: &OrchestrationService,
    f: &Fixture,
    r: &Value,
) -> Result<Value, OrchestrationError> {
    call(
        owner,
        json!({"type":"review","statement":f.sign(trust::SUBSCRIPTION_DOMAIN,r)}),
    )
}
fn apply(
    owner: &OrchestrationService,
    f: &Fixture,
    r: &Value,
    receipt: &Value,
) -> Result<Value, OrchestrationError> {
    call(
        owner,
        json!({"type":"apply","statement":f.sign(trust::SUBSCRIPTION_DOMAIN,r),
        "review":receipt["review"],"confirmed":true}),
    )
}
fn history(owner: &OrchestrationService) -> Value {
    call(owner, json!({"type":"history"})).unwrap()
}
fn compare(owner: &OrchestrationService, receipt: &Value) -> Result<Value, OrchestrationError> {
    let entry = &receipt["summary"]["balance"];
    call(
        owner,
        json!({"type":"compare","cycleRef":entry["cycleRef"],"revision":entry["revision"]}),
    )
}
fn invoice(
    owner: &OrchestrationService,
    f: &Fixture,
    dispatch: &str,
    revision: i64,
    coverage: u64,
) {
    let mut bill = f.invoice(dispatch);
    bill["revision"] = json!(revision);
    bill["subscription"] = json!({"planId":"monthly","coveredNano":coverage.to_string()});
    bill["totalNano"] = json!((17 - coverage).to_string());
    owner
        .store_guard()
        .unwrap()
        .import_statement(
            &AuthenticatedPrincipal::desktop_human("main", 110),
            &json!({"statement":f.sign(trust::INVOICE_DOMAIN,&bill)}),
            false,
            110,
        )
        .unwrap();
}
fn count(owner: &OrchestrationService) -> i64 {
    owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT COUNT(*) FROM billing_subscription_balances",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn r226_signed_quota_is_separate_from_held_turns_and_never_changes_the_budget() {
    let f = Fixture::new();
    let (_dir, owner, id) = setup(&f, false);
    invoice(&owner, &f, &id, 1, 7);
    let read = || {
        serde_json::to_value(
            owner
                .store_guard()
                .unwrap()
                .query_budget_status(SCOPE)
                .unwrap(),
        )
        .unwrap()
    };
    let before = read();
    let bill = report(&f, &id);
    let preview = review(&owner, &f, &bill).unwrap();
    assert_eq!(count(&owner), 0);
    assert_eq!(
        preview["summary"]["detail"],
        json!({
            "status":"verified","turns":1,"coveredNano":"7","held":1,"newer":1,"aboveReported":true
        })
    );
    let result = apply(&owner, &f, &bill, &preview).unwrap();
    assert_eq!(result["summary"], preview["summary"]);
    assert_eq!(result["summary"]["balance"]["remainingNano"], "94");
    assert_eq!(read(), before);
    for secret in [
        id.as_str(),
        "verified-a",
        "test-issuer",
        "proof-7",
        "report-1",
        "signatureHex",
        "envelope",
    ] {
        assert!(!result.to_string().contains(secret));
    }
    assert!(apply(&owner, &f, &bill, &preview).is_err());
    let repeat = review(&owner, &f, &bill).unwrap();
    assert_eq!(repeat["summary"]["replay"], true);
    apply(&owner, &f, &bill, &repeat).unwrap();
    assert_eq!(count(&owner), 1);
    invoice(&owner, &f, &id, 2, 4);
    let detail = compare(&owner, &result).unwrap();
    assert_eq!(detail["detail"]["coveredNano"], "4");
    assert_eq!(detail["detail"]["aboveReported"], false);
    assert_eq!(detail["balance"]["remainingNano"], "94");
}

#[test]
fn r226_invalid_signer_purpose_account_currency_interval_or_full_width_math_has_no_effect() {
    let f = Fixture::new();
    let (_dir, owner, id) = setup(&f, true);
    let report = report(&f, &id);
    for domain in [trust::INVOICE_DOMAIN, trust::IDENTITY_DOMAIN] {
        let raw = f.sign(domain, &report);
        assert!(call(&owner, json!({"type":"review","statement":raw})).is_err());
    }
    for (k, v) in [
        ("dispatchId", json!("elsewhere")),
        ("cycleEndMs", json!(100)),
        ("cycleStartMs", json!(108)),
        ("profileGeneration", json!("old")),
        ("revision", json!(0)),
        ("issuedAtMs", json!(106)),
        ("observedAtMs", json!(201)),
        ("currency", json!("XYZ")),
        ("planId", json!("../other")),
        ("reportId", json!("")),
        ("usedNano", json!("06")),
        ("usedNano", json!("101")),
        ("remainingNano", json!("93")),
        ("grantedNano", json!(format!("{}0", u128::MAX))),
        ("another", json!(true)),
    ] {
        let mut invalid = report.clone();
        invalid[k] = v;
        assert!(review(&owner, &f, &invalid).is_err(), "accepted {k}");
    }
    for k in ["account", "instance", "proofId", "keyId", "provider"] {
        let mut invalid = report.clone();
        invalid["identity"][k] = json!("unknown");
        assert!(
            review(&owner, &f, &invalid).is_err(),
            "accepted changed {k}"
        );
    }
    let mut full = report;
    full["grantedNano"] = json!(u128::MAX.to_string());
    full["remainingNano"] = json!((u128::MAX - 6).to_string());
    full["currency"] = json!("EUR");
    assert!(review(&owner, &f, &full).is_ok());
    f.pin(true);
    assert!(review(&owner, &f, &full).is_err());
    assert_eq!(count(&owner), 0);
}

#[test]
fn r226_revisions_are_monotonic_nonoverlapping_and_immutable_even_for_replace() {
    let f = Fixture::new();
    let (_dir, owner, id) = setup(&f, true);
    let a = report(&f, &id);
    let first = review(&owner, &f, &a).unwrap();
    apply(&owner, &f, &a, &first).unwrap();
    let mut b = a.clone();
    b["revision"] = json!(2);
    b["usedNano"] = json!("3");
    b["remainingNano"] = json!("97");
    for (k, v) in [
        ("cycleStartMs", json!(101)),
        ("cycleEndMs", json!(201)),
        ("reportId", json!("other")),
        ("currency", json!("EUR")),
        ("issuedAtMs", json!(108)),
        ("observedAtMs", json!(106)),
        ("revision", json!(1)),
    ] {
        let mut invalid = b.clone();
        invalid[k] = v;
        assert!(review(&owner, &f, &invalid).is_err(), "accepted {k}");
    }
    let next = review(&owner, &f, &b).unwrap();
    assert_eq!(next["summary"]["previous"], first["summary"]["balance"]);
    apply(&owner, &f, &b, &next).unwrap();
    assert!(review(&owner, &f, &a).is_err());
    assert!(compare(&owner, &first).is_err());
    assert_eq!(
        history(&owner)["items"],
        json!([next["summary"]["balance"]])
    );
    assert_eq!(count(&owner), 2);
    let guard = owner.store_guard().unwrap();
    for sql in [
        "DELETE FROM billing_subscription_balances",
        "UPDATE billing_subscription_balances SET revision=9",
        "INSERT OR REPLACE INTO billing_subscription_balances SELECT * FROM billing_subscription_balances",
        "INSERT OR REPLACE INTO billing_subscription_balances SELECT 1,profile_generation,series_ref,cycle_ref,cycle_start_ms,cycle_end_ms,3,envelope,received_at_ms FROM billing_subscription_balances LIMIT 1",
    ] {
        assert!(guard.conn.execute_batch(sql).is_err());
    }
}

#[test]
fn r226_revocation_locks_supersession_and_unacknowledged_previews_cannot_commit() {
    let f = Fixture::new();
    let (_dir, owner, id) = setup(&f, true);
    let bill = report(&f, &id);
    let action = json!({"type":"history"});
    let epoch = owner.vault_epoch();
    assert!(execute(&owner, "other", epoch, request(action.clone())).is_err());
    let memory = OrchestrationService::open_in_memory("generation-a").unwrap();
    assert!(
        execute(
            &memory,
            "main",
            memory.vault_epoch(),
            request(action.clone())
        )
        .is_err()
    );
    assert!(
        execute(
            &owner,
            "main",
            epoch,
            serde_json::from_value(json!({"generation":"old","action":action})).unwrap()
        )
        .is_err()
    );
    let old = review(&owner, &f, &bill).unwrap();
    let preview = review(&owner, &f, &bill).unwrap();
    assert!(apply(&owner, &f, &bill, &old).is_err());
    let dismiss = json!({"type":"dismiss","review":preview["review"]});
    assert_eq!(
        call(&owner, dismiss.clone()).unwrap()["status"],
        "dismissed"
    );
    assert!(call(&owner, dismiss).is_err());
    let preview = review(&owner, &f, &bill).unwrap();
    assert!(
        call(
            &owner,
            json!({"type":"apply","review":preview["review"],
        "confirmed":false,"statement":f.sign(trust::SUBSCRIPTION_DOMAIN,&bill)})
        )
        .is_err()
    );
    assert!(apply(&owner, &f, &bill, &preview).is_err());
    let preview = review(&owner, &f, &bill).unwrap();
    f.pin(true);
    assert!(apply(&owner, &f, &bill, &preview).is_err());
    f.pin(false);
    let preview = review(&owner, &f, &bill).unwrap();
    owner.on_vault_locked(now_ms()).unwrap();
    assert!(execute(&owner, "main", epoch, request(action.clone())).is_err());
    owner.on_vault_unlocked();
    assert!(execute(&owner, "main", epoch, request(action)).is_err());
    assert!(apply(&owner, &f, &bill, &preview).is_err());
    assert_eq!(count(&owner), 0);
}

#[test]
fn r226_equal_amount_correction_or_altered_envelope_requires_a_fresh_review() {
    let f = Fixture::new();
    let (_dir, owner, id) = setup(&f, true);
    let a = report(&f, &id);
    invoice(&owner, &f, &id, 1, 6);
    let preview = review(&owner, &f, &a).unwrap();
    assert_eq!(preview["summary"]["detail"]["held"], 0);
    invoice(&owner, &f, &id, 2, 6);
    assert!(apply(&owner, &f, &a, &preview).is_err());
    let fresh = review(&owner, &f, &a).unwrap();
    assert_eq!(preview["summary"], fresh["summary"]);
    let mut b = a.clone();
    b["reportId"] = json!("valid-but-other");
    assert!(apply(&owner, &f, &b, &fresh).is_err());
    assert_eq!(count(&owner), 0);
    let mut b = a;
    b["currency"] = json!("JPY");
    let mismatched = review(&owner, &f, &b).unwrap();
    assert_eq!(
        mismatched["summary"]["detail"],
        json!({"status":"unverified"})
    );
}

#[test]
fn r226_pages_revalidate_issuer_after_restart_and_never_merge_a_changed_watermark() {
    let f = Fixture::new();
    let (_dir, owner, id) = setup(&f, true);
    let profile = owner.data_dir().unwrap().to_path_buf();
    let mut balance = report(&f, &id);
    for n in 0..13 {
        let start = 100 + n * 100;
        balance["cycleStartMs"] = json!(start);
        balance["cycleEndMs"] = json!(start + 100);
        balance["observedAtMs"] = json!(start + 7);
        balance["issuedAtMs"] = json!(start + 8);
        let preview = review(&owner, &f, &balance).unwrap();
        apply(&owner, &f, &balance, &preview).unwrap();
    }
    let pending = review(&owner, &f, &balance).unwrap();
    drop(owner);
    let owner = OrchestrationService::open_persistent(&profile, "generation-a").unwrap();
    assert!(apply(&owner, &f, &balance, &pending).is_err());
    let page = history(&owner);
    assert_eq!(page["items"].as_array().unwrap().len(), 12);
    let load = json!({"type":"history","cursor":page["cursor"]});
    let last = call(&owner, load.clone()).unwrap();
    assert!(last["cursor"].is_null());
    assert_eq!(last["items"][0]["cycleStartMs"], 100);
    balance["revision"] = json!(2);
    let next = review(&owner, &f, &balance).unwrap();
    apply(&owner, &f, &balance, &next).unwrap();
    assert!(call(&owner, load).is_err());
    f.pin(true);
    let hidden = history(&owner);
    assert_eq!(hidden["items"], json!([]));
    assert_eq!(hidden["unverified"], 12);
    assert!(compare(&owner, &next).is_err());
}

#[test]
fn r226_v28_migration_keeps_existing_bills_and_creates_no_inferred_subscription() {
    let f = Fixture::new();
    let (_dir, owner, id) = setup(&f, true);
    invoice(&owner, &f, &id, 1, 5);
    {
        let s = owner.store_guard().unwrap();
        s.conn
            .execute_batch("DROP TABLE billing_subscription_balances; PRAGMA user_version=28;")
            .unwrap();
        for _ in 0..2 {
            initialize_connection(&s.conn).unwrap();
            let version: i32 = s
                .conn
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .unwrap();
            assert_eq!(version, ORCHESTRATION_SCHEMA_VERSION);
            let bills: i64 = s
                .conn
                .query_row("SELECT COUNT(*) FROM billing_turn_statements", [], |r| {
                    r.get(0)
                })
                .unwrap();
            assert_eq!(bills, 1);
        }
    }
    assert_eq!(count(&owner), 0);
}

#[path = "subscription_boundary_tests.rs"]
mod boundary_tests;

#[path = "subscription_inbox_tests.rs"]
mod inbox_tests;

#[path = "subscription_comparison_tests.rs"]
mod comparison_tests;
