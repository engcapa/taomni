use super::*;
use crate::orchestration::{
    contract::{ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest},
    service::OrchestrationService,
};
const SCOPE: &str = "source:codex";

fn owner() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", 100)
}

fn ledger() -> OrchestrationService {
    let host = OrchestrationService::open_in_memory("history").unwrap();
    host.commit(|s| {
        s.set_budget_policy(SCOPE, 1_000, Some(200), 100)?;
        for (id, cost) in [("first", 20), ("second", 30)] {
            s.reserve_budget_turn(SCOPE, id, "t", Some(cost), true, 120)?;
            s.settle_budget_turn(SCOPE, id, "t", cost, "settled", 130)?;
        }
        for close in (200..=4_300).step_by(100) {
            s.renew_budget_policy(&owner(), SCOPE, close, close + 100, 1_000, close + 1)?;
        }
        s.conn
            .execute_batch(
                "UPDATE budget_reservations SET settled_nano='40' WHERE dispatch_id='first';
            UPDATE budget_reservations SET settled_nano='10' WHERE dispatch_id='second';",
            )
            .unwrap();
        Ok(())
    })
    .unwrap();
    host
}

fn read(
    host: &OrchestrationService,
    id: &str,
    actor: &AuthenticatedPrincipal,
    params: Value,
) -> Option<Value> {
    let result = host.execute(
        actor,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: id.into(),
            command: "budget.status".into(),
            params,
        },
    );
    assert_eq!(result.ok, result.result.is_some());
    result.result
}

fn status(host: &OrchestrationService) -> Value {
    read(host, "latest", &owner(), json!({"scopeKey":SCOPE})).unwrap()
}

fn request(latest: &Value, page: &Value) -> Value {
    json!({"scopeKey":SCOPE,"historyReview":latest["renewalReview"],
        "historyBeforeMs":page["closedPeriods"].as_array().unwrap().last().unwrap()["previousResetAtMs"]})
}

#[test]
fn r194_exact_earlier_pages_reconcile_late_deltas_beyond_the_last_twenty_closes() {
    let host = ledger();
    let latest = status(&host);
    assert_eq!(latest["totalCommittedNano"], "20");
    let adjustments = json!({"settledNano":"50","increaseNano":"20","creditNano":"20",
        "reservedNano":"0","unknownNano":"0"});
    assert_eq!(
        latest["historyRemainder"],
        json!({"periodCount":22,"amounts":adjustments})
    );
    let middle = read(&host, "middle", &owner(), request(&latest, &latest)).unwrap();
    assert_eq!(middle["historyReview"], latest["renewalReview"]);
    assert_eq!(middle["historyBeforeMs"], 2_400);
    assert_eq!(middle["closedPeriods"].as_array().unwrap().len(), 20);
    assert_eq!(
        middle["historyRemainder"],
        json!({"periodCount":2,"amounts":adjustments})
    );
    let last = read(&host, "end", &owner(), request(&latest, &middle)).unwrap();
    assert_eq!(last["historyBeforeMs"], 400);
    assert_eq!(last["periodAdjustments"]["200"], adjustments);
    assert_eq!(last["closedPeriods"].as_array().unwrap().len(), 2);
    assert_eq!(last["closedPeriods"][1]["closingSettledNano"], "50");
    assert_eq!(last["historyRemainder"]["periodCount"], 0);
    for amount in last["historyRemainder"]["amounts"]
        .as_object()
        .unwrap()
        .values()
    {
        assert_eq!(amount, "0");
    }
    assert!(read(&host, "past", &owner(), request(&latest, &last)).is_none());
    assert!(!last.to_string().contains("first"));
    assert!(!last.to_string().contains("second"));
}

#[test]
fn r194_history_cursor_cannot_mix_authorities_scopes_or_offsetting_revisions() {
    let host = ledger();
    let latest = status(&host);
    let p = request(&latest, &latest);
    assert!(
        read(
            &host,
            "detached",
            &AuthenticatedPrincipal::desktop_human("detached", 100),
            p.clone()
        )
        .is_none()
    );
    for (i, (key, val)) in [
        ("historyBeforeMs", json!(2300)),
        ("historyBeforeMs", json!(2501)),
        ("historyBeforeMs", json!(0)),
        ("historyReview", json!(null)),
        ("scopeKey", json!("source:claude")),
        ("compositeForRun", json!("unrelated")),
    ]
    .into_iter()
    .enumerate()
    {
        let mut altered = p.clone();
        altered[key] = val;
        assert!(read(&host, &format!("invalid-{i}"), &owner(), altered).is_none());
    }
    host.commit(|s| {
        assert!(s.earlier_budget_history(&owner(), SCOPE, &p, true).is_err());
        s.conn
            .execute_batch(
                "UPDATE budget_reservations SET settled_nano='41' WHERE dispatch_id='first';
            UPDATE budget_reservations SET settled_nano='9' WHERE dispatch_id='second';",
            )
            .unwrap();
        Ok(())
    })
    .unwrap();
    assert!(read(&host, "changed", &owner(), p).is_none());
    let new = read(&host, "fresh", &owner(), json!({"scopeKey":SCOPE})).unwrap();
    assert_ne!(new["renewalReview"], latest["renewalReview"]);
    assert_eq!(
        new["historicalSettledNano"],
        latest["historicalSettledNano"]
    );
    assert_eq!(new["historyRemainder"]["amounts"]["creditNano"], "21");
}

#[test]
fn r194_rollover_records_both_directions_without_netted_refunds_or_later_rewrites() {
    let host = ledger();
    let mut s = host.store_guard().unwrap();
    s.reserve_budget_turn(SCOPE, "current", "t", Some(980), true, 4_330)
        .unwrap();
    assert!(
        s.reserve_budget_turn(SCOPE, "over", "t", Some(1), true, 4_335)
            .is_err()
    );
    s.settle_budget_turn(SCOPE, "current", "t", 980, "settled", 4_340)
        .unwrap();
    s.renew_budget_policy(&owner(), SCOPE, 4_400, 4_500, 1_000, 4_401)
        .unwrap();
    let now = run_budget::status(&s, SCOPE).unwrap();
    assert_eq!(now["closedPeriods"][0]["closingCreditNano"], "20");
    assert_eq!(now["closedPeriods"][0]["closingLateCarryNano"], "20");
    assert_eq!(now["closedPeriods"][0]["closingSettledNano"], "980");
    assert_eq!(now["totalCommittedNano"], "0");
    assert_eq!(now["historyRemainder"]["amounts"]["creditNano"], "0");
    s.conn
        .execute_batch(
            "UPDATE budget_reservations SET settled_nano='4' WHERE dispatch_id='second';",
        )
        .unwrap();
    let newer = run_budget::status(&s, SCOPE).unwrap();
    assert_eq!(newer["closedPeriods"][0], now["closedPeriods"][0]);
    assert_eq!(newer["historyRemainder"]["amounts"]["creditNano"], "6");
    assert_eq!(newer["totalCommittedNano"], "0");
    assert!(
        s.conn
            .execute(
                "UPDATE budget_cycle_rollovers SET closing_credit_nano='4'",
                []
            )
            .is_err()
    );
    assert!(
        s.conn
            .execute(
                "INSERT OR REPLACE INTO budget_cycle_rollovers
        SELECT * FROM budget_cycle_rollovers WHERE previous_reset_at_ms=4400",
                []
            )
            .is_err()
    );
}

#[test]
fn r194_v26_rollovers_stay_unclassified_through_read_only_access_and_upgrade() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("legacy.db");
    {
        let mut s = OrchestrationStore::open(&path, "history").unwrap();
        s.set_budget_policy(SCOPE, 100, Some(200), 100).unwrap();
        s.renew_budget_policy(&owner(), SCOPE, 200, 300, 100, 201)
            .unwrap();
        s.conn
            .execute_batch(
                "ALTER TABLE budget_cycle_rollovers DROP COLUMN closing_credit_nano;
            DROP TRIGGER budget_cycle_no_replace; PRAGMA user_version=26;",
            )
            .unwrap();
    }
    {
        let s = OrchestrationStore::open_read_only(&path, "history").unwrap();
        let old = run_budget::status(&s, SCOPE).unwrap();
        assert!(old["closedPeriods"][0].get("closingCreditNano").is_none());
        assert_eq!(
            s.conn
                .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            26
        );
    }
    for i in 0..2 {
        let mut s = OrchestrationStore::open(&path, "history").unwrap();
        if i == 0 {
            s.renew_budget_policy(&owner(), SCOPE, 300, 400, 100, 301)
                .unwrap();
            s.conn.execute_batch("PRAGMA user_version=26").unwrap();
        }
        let status = run_budget::status(&s, SCOPE).unwrap();
        assert!(
            status["closedPeriods"][1]
                .get("closingCreditNano")
                .is_none()
        );
        if i == 1 {
            assert_eq!(status["closedPeriods"][0]["closingCreditNano"], "0");
        }
    }
}

#[test]
fn r194_paging_requires_the_original_unlocked_epoch_but_normal_status_stays_readable() {
    let host = ledger();
    let latest = status(&host);
    let req = OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: "delayed-page".into(),
        command: "budget.status".into(),
        params: request(&latest, &latest),
    };
    let epoch = host.capture_request_epoch(req.authority_key()).unwrap();
    host.on_vault_locked(5_000).unwrap();
    assert!(host.capture_request_epoch(req.authority_key()).is_err());
    assert!(read(&host, "locked", &owner(), req.params.clone()).is_none());
    assert!(read(&host, "balance", &owner(), json!({"scopeKey":SCOPE})).is_some());
    host.on_vault_unlocked();
    let result = host.execute_at_epoch(&owner(), req.clone(), Ok(None), epoch);
    assert!(!result.ok);
    assert_eq!(result.error.unwrap().code, ErrorCode::VaultLocked);
    assert!(host.execute(&owner(), req).ok);
}
