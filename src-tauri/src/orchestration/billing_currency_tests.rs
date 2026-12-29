use super::*;

fn foreign(f: &Fixture, id: &str) -> Value {
    let mut bill = f.invoice(id);
    bill["currency"] = json!("EUR");
    bill["subscription"] = json!({"planId":"monthly","coveredNano":"7"});
    bill["totalNano"] = json!("10");
    bill["usdSettlement"] = json!({
        "quote":{"quoteId":"december","effectiveAtMs":102,"usdNumerator":"11","sourceDenominator":"10"},
        "grossNano":"28","totalNano":"11"
    });
    bill
}

fn submit(
    store: &mut OrchestrationStore,
    f: &Fixture,
    bill: &Value,
) -> Result<Value, OrchestrationError> {
    let actor = AuthenticatedPrincipal::desktop_human("main", 110);
    store
        .import_statement(
            &actor,
            &json!({"statement":f.sign(trust::INVOICE_DOMAIN,bill)}),
            false,
            110,
        )
        .map(|r| r.1)
}

#[test]
fn r83_signed_subscription_and_currency_corrections_use_only_the_original_quote() {
    let f = Fixture::new();
    let mut store = OrchestrationStore::open_in_memory("generation-a").unwrap();
    let (id, epoch) = seeded(&mut store, &f, true);
    store
        .fence_stopped_actor(&id, Some(epoch), &exit(true), 106)
        .unwrap();
    let mut bill = foreign(&f, &id);
    let paid = submit(&mut store, &f, &bill).unwrap();
    assert_eq!(paid["totalNano"], "10");
    assert_eq!(paid["currency"], "EUR");
    assert_eq!(paid["budgetNano"], "11");
    assert_eq!(paid["held"], false);
    assert_eq!(store.query_budget_status(SCOPE).unwrap().settled_nano, "11");
    let owner = AuthenticatedPrincipal::desktop_human("main", 201);
    store
        .renew_budget_policy(&owner, SCOPE, 200, 400, 100, 201)
        .unwrap();
    bill["revision"] = json!(2);
    let mut other = bill.clone();
    other["usdSettlement"]["quote"]["quoteId"] = json!("new-quote");
    assert!(submit(&mut store, &f, &other).is_err());
    other = bill.clone();
    other["subscription"]["planId"] = json!("other");
    assert!(submit(&mut store, &f, &other).is_err());
    other = bill.clone();
    other["currency"] = json!("JPY");
    assert!(submit(&mut store, &f, &other).is_err());
    bill["subscription"]["coveredNano"] = json!("6");
    bill["totalNano"] = json!("11");
    bill["usdSettlement"]["totalNano"] = json!("13");
    let paid = submit(&mut store, &f, &bill).unwrap();
    assert_eq!(paid["budgetNano"], "13");
    assert_eq!(submit(&mut store, &f, &bill).unwrap(), paid);
    let budget = store.query_budget_status(SCOPE).unwrap();
    assert_eq!(budget.late_settled_carry_nano, "2");
    assert_eq!(budget.historical_settled_nano, "13");
    f.pin(true);
    store
        .reconcile_dispatch_budgets_from_ledger(&id, 205)
        .unwrap();
    assert!(
        store
            .query_budget_status(SCOPE)
            .unwrap()
            .previous_period_unresolved
    );
}

#[test]
fn r83_missing_or_inconsistent_conversion_never_releases_a_hold() {
    let f = Fixture::new();
    let mut store = OrchestrationStore::open_in_memory("generation-a").unwrap();
    let (id, epoch) = seeded(&mut store, &f, true);
    store
        .fence_stopped_actor(&id, Some(epoch), &exit(true), 106)
        .unwrap();
    let bill = foreign(&f, &id);
    for (path, bad) in [
        ("/currency", json!("USD")),
        ("/currency", json!("XXX")),
        ("/usdSettlement", Value::Null),
        ("/usdSettlement/totalNano", json!("10")),
        ("/usdSettlement/grossNano", json!("27")),
        ("/usdSettlement/quote/effectiveAtMs", json!(106)),
        ("/usdSettlement/quote/sourceDenominator", json!("0")),
        ("/usdSettlement/quote/usdNumerator", json!("011")),
        ("/subscription/coveredNano", json!("26")),
        ("/subscription/planId", json!("")),
    ] {
        let mut changed = bill.clone();
        *changed.pointer_mut(path).unwrap() = bad;
        assert!(submit(&mut store, &f, &changed).is_err(), "{path}");
    }
    assert_eq!(store.query_budget_status(SCOPE).unwrap().unknown_nano, "20");
    assert!(!store.has_statement(&id, "turn-1").unwrap());
}

#[test]
fn r84_history_revalidates_latest_charge_across_restart_and_hides_private_inputs() {
    let temp = tempfile::tempdir().unwrap();
    let open = || OrchestrationService::open_persistent(temp.path(), "generation-a").unwrap();
    let f = Fixture::new();
    let svc = open();
    let (id, epoch) = svc.with_store(|s| Ok(seeded(s, &f, true))).unwrap();
    let mut bill = foreign(&f, &id);
    svc.commit(|s| submit(s, &f, &bill)).unwrap();
    let read = |svc: &OrchestrationService| {
        history::read(
            svc,
            "main",
            svc.capture_request_epoch(history::COMMAND).unwrap(),
            "generation-a",
            None,
            None,
        )
        .unwrap()
    };
    assert_eq!(read(&svc)["items"][0]["held"], true);
    svc.commit(|s| s.fence_stopped_actor(&id, Some(epoch), &exit(true), 106))
        .unwrap();
    bill["revision"] = json!(2);
    svc.commit(|s| submit(s, &f, &bill)).unwrap();
    drop(svc);
    let current = open();
    let report = read(&current);
    let items = report["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    let row = &items[0];
    assert_eq!(row["revision"], "2");
    assert_eq!(row["held"], false);
    assert_eq!(row["budgetNano"], "11");
    assert_eq!(row["coveredNano"], "7");
    for field in [
        "verified-a",
        "signatureHex",
        "nativeSession",
        "proof-7",
        "credential",
        &id,
    ] {
        assert!(!report.to_string().contains(field));
    }
    let epoch = current.capture_request_epoch(history::COMMAND).unwrap();
    assert!(history::read(&current, "other", epoch, "generation-a", None, None).is_err());
    assert!(history::read(&current, "main", epoch, "wrong", None, None).is_err());
    f.pin(true);
    let revoked = read(&current);
    assert_eq!(revoked["unavailable"], 1);
    assert_eq!(revoked["items"], json!([]));
    current.on_vault_locked(now_ms()).unwrap();
    assert!(history::read(&current, "main", epoch, "generation-a", None, None).is_err());
    current.on_vault_unlocked();
    assert!(history::read(&current, "main", epoch, "generation-a", None, None).is_err());
}

#[test]
fn r84_cursor_rejects_intervening_import_and_never_projects_unverified_data() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "generation-a").unwrap();
    let f = Fixture::new();
    let (id, _) = svc.with_store(|s| Ok(seeded(s, &f, true))).unwrap();
    let add = |i| {
        svc.commit(|s| {
        s.conn.execute("INSERT INTO billing_turn_statements(dispatch_id,reservation_turn_id,revision,envelope,received_at_ms)
            VALUES(?1,?2,1,'unavailable secret',109)",params![id,format!("t-{i}")]).unwrap();
        Ok(())
    }).unwrap()
    };
    for i in 0..13 {
        add(i);
    }
    let read = |cursor| {
        history::read(
            &svc,
            "main",
            svc.capture_request_epoch(history::COMMAND).unwrap(),
            "generation-a",
            cursor,
            None,
        )
    };
    let first = read(None).unwrap();
    assert!(!first.to_string().contains("secret"));
    assert_eq!(first["unavailable"], 12);
    let next = || Some(serde_json::from_value(first["next"].clone()).unwrap());
    assert_eq!(read(next()).unwrap()["unavailable"], 1);
    add(13);
    assert!(read(next()).is_err());
}

#[test]
fn r85_unconfirmed_exit_holds_the_higher_signed_usd_amount_until_reconciliation() {
    let f = Fixture::new();
    let mut store = OrchestrationStore::open_in_memory("generation-a").unwrap();
    let (id, epoch) = seeded(&mut store, &f, true);
    let mut bill = foreign(&f, &id);
    bill["usdSettlement"]["quote"]["usdNumerator"] = json!("101");
    bill["usdSettlement"]["grossNano"] = json!("253");
    bill["usdSettlement"]["totalNano"] = json!("101");
    let held = submit(&mut store, &f, &bill).unwrap();
    assert_eq!(held["held"], true);
    let status = store.query_budget_status(SCOPE).unwrap();
    assert_eq!(status.unknown_nano, "101");
    assert_eq!(status.settled_nano, "0");
    assert!(status.warned_80 && status.blocked);
    assert!(
        store
            .reserve_budget_turn(SCOPE, "other", "t", Some(1), true, 111)
            .is_err()
    );

    // A lower revision of the cost is not exit evidence. Do not free
    // any capacity while the earlier observation remains unresolved.
    bill["revision"] = json!(2);
    bill["totalNano"] = json!("1");
    bill["subscription"]["coveredNano"] = json!("16");
    bill["usdSettlement"]["totalNano"] = json!("11");
    assert_eq!(submit(&mut store, &f, &bill).unwrap()["held"], true);
    assert_eq!(
        store.query_budget_status(SCOPE).unwrap().unknown_nano,
        "101"
    );
    store
        .fence_stopped_actor(&id, Some(epoch), &exit(true), 120)
        .unwrap();
    let settled = store.query_budget_status(SCOPE).unwrap();
    assert_eq!(settled.settled_nano, "11");
    assert_eq!(settled.unknown_nano, "0");
    assert!(!settled.blocked);
    assert!(settled.warned_80);
}

#[test]
fn r194_signed_subscription_changes_remain_separate_across_three_budget_closes() {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("generation-a").unwrap();
    let (id, epoch) = seeded(&mut s, &f, true);
    s.fence_stopped_actor(&id, Some(epoch), &exit(true), 106)
        .unwrap();
    let actor = AuthenticatedPrincipal::desktop_human("main", 109);
    let mut bill = foreign(&f, &id);
    submit(&mut s, &f, &bill).unwrap();
    s.renew_budget_policy(&actor, SCOPE, 200, 300, 100, 201)
        .unwrap();

    // The original EUR quote survives both later subscription changes.
    // Ten EUR nano-units originally cost eleven USD nano-units.
    for (rev, when, covered, net, usd, credit, carry) in [
        (2, 215, "12", "5", "6", "5", "0"),
        (3, 315, "5", "12", "14", "0", "8"),
    ] {
        bill["revision"] = json!(rev);
        bill["issuedAtMs"] = json!(when);
        bill["subscription"]["coveredNano"] = json!(covered);
        bill["totalNano"] = json!(net);
        bill["usdSettlement"]["totalNano"] = json!(usd);
        let envelope = json!({"statement":f.sign(trust::INVOICE_DOMAIN,&bill)});
        let (_, receipt, _, _) = s
            .import_statement(&actor, &envelope, false, when + 1)
            .unwrap();
        assert_eq!(receipt["budgetNano"], usd);
        assert_eq!(receipt["held"], false);
        let before = crate::orchestration::run_budget::status(&s, SCOPE).unwrap();
        assert_eq!(before["periodAdjustments"]["200"]["creditNano"], credit);
        assert_eq!(before["lateSettledCarryNano"], carry);
        assert_eq!(before["totalCommittedNano"], carry);
        let end = when + 85;
        s.renew_budget_policy(&actor, SCOPE, end, end + 100, 100, end + 1)
            .unwrap();
        let after = crate::orchestration::run_budget::status(&s, SCOPE).unwrap();
        assert_eq!(after["closedPeriods"][0]["closingCreditNano"], credit);
        assert_eq!(after["closedPeriods"][0]["closingLateCarryNano"], carry);
        assert_eq!(after["totalCommittedNano"], "0");
        assert_eq!(after["historicalSettledNano"], usd);
        s.import_statement(&actor, &envelope, false, end + 2)
            .unwrap();
        assert_eq!(
            crate::orchestration::run_budget::status(&s, SCOPE).unwrap(),
            after
        );
    }
    let history = s.budget_cycle_history(SCOPE).unwrap();
    let rows = json!(history);
    assert_eq!(rows[0]["closingLateCarryNano"], "8");
    assert_eq!(rows[1]["closingCreditNano"], "5");
    assert_eq!(rows[2]["closingSettledNano"], "11");
}

#[path = "billing_settlement_tests.rs"]
mod settlement_tests;
