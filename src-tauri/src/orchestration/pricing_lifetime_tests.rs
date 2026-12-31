//! Offline price envelopes signed by the existing disposable test authority.
use super::*;
use crate::orchestration::{
    usage::{CacheWriteRates, TokenUsage, calculate_cost, calculate_with_lifetimes},
    usage_ledger::CanonicalUsageInput,
};

#[path = "pricing_service_tests.rs"]
mod services;

fn feed(sequence: i64, short: u64, long: u64) -> Value {
    json!({"issuer":"fixture","keyId":"fixture-1","endpoint":SOURCE,
        "sequence":sequence,"validFromMs":100,"validUntilMs":600,
        "cacheWritePricing":"perLifetime",
        "rates":[{"modelId":"model","pricingVersion":format!("signed:fixture:{sequence}"),
        "currency":"USD","inputNanoPerToken":7,"outputNanoPerToken":17,"cacheReadNanoPerToken":2,
        "cacheWriteByLifetime":{"fiveMinuteNanoPerToken":short,"oneHourNanoPerToken":long}}]})
}

fn sign(f: &Fixture, v: Value) -> Vec<u8> {
    let payload = v.to_string();
    let signature = f.0.sign(&[DOMAIN, payload.as_bytes()].concat());
    serde_json::to_vec(&json!({"payload":payload,"signatureHex":hex::encode(signature.to_bytes())}))
        .unwrap()
}

fn setup() -> (Fixture, OrchestrationStore) {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("fixture").unwrap();
    s.publish_price_response(SOURCE, &sign(&f, feed(1, 5, 11)), 200)
        .unwrap();
    (f, s)
}

fn record(short: u64, long: u64) -> CanonicalUsageInput {
    CanonicalUsageInput {
        record_key: "observed".into(),
        source_kind: "claude_jsonl".into(),
        provider_instance: "claude-code".into(),
        account_scope: "acct".into(),
        model: "model".into(),
        session_id: "session".into(),
        turn_id: Some("turn".into()),
        request_id: Some("request".into()),
        dispatch_id: Some("dispatch".into()),
        category: "primary".into(),
        non_cached_input: 0,
        cache_read: 0,
        cache_write_5m: short,
        cache_write_1h: long,
        output: 0,
        reasoning: 0,
        usage_quality: "confirmed".into(),
        reported_cost_nano: None,
        observed_at_ms: 210,
        correction_reason: None,
    }
}

fn reserve(s: &mut OrchestrationStore) {
    s.conn.execute_batch(
        "INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
         VALUES('run','project','main','cost','human','claude-code','v1','active',199);
         INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
         VALUES('task','run','cost','claude-code','main','{}','[]','running',200,200);
         INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,submission,slot_held,created_at)
         VALUES('dispatch','task',1,'claude-code','local','wt','grant','active','observed',1,201);",
    ).unwrap();
    s.set_budget_policy("scope", 1000, None, 201).unwrap();
    s.reserve_budget_turn("scope", "dispatch", "turn", Some(300), true, 202)
        .unwrap();
}

// A reservation alone is not a terminal dispatch. Late observations can
// settle its remaining balance only after the dispatcher has closed it.
fn finish(s: &mut OrchestrationStore) {
    s.atomic(|store| {
        store.conn.execute_batch(
            "UPDATE dispatches SET state='settled',slot_held=0,settled_at=230 WHERE id='dispatch';
             UPDATE tasks SET state='completed',updated_at=230 WHERE id='task';"
        ).unwrap();
        store.settle_dispatch_budgets("dispatch", "settled", 230)
    })
    .unwrap();
}

#[test]
fn r1311_signed_extensions_require_the_mode_and_both_rates_without_a_flat_rate() {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("fixture").unwrap();
    for case in [
        "missing",
        "unpaired",
        "null",
        "unsupported",
        "object",
        "empty",
        "unknown",
        "partial",
        "flat",
        "large",
        "negative",
        "invalid",
    ] {
        let mut v = feed(1, 5, 11);
        let rate = &mut v["rates"][0];
        match case {
            "missing" => {
                v.as_object_mut().unwrap().remove("cacheWritePricing");
            }
            "unpaired" => {
                rate.as_object_mut().unwrap().remove("cacheWriteByLifetime");
            }
            "null" => v["cacheWritePricing"] = Value::Null,
            "object" => v["cacheWritePricing"] = json!({"perLifetime":null}),
            "unsupported" => v["cacheWritePricing"] = json!("unknown"),
            "empty" => rate["cacheWriteByLifetime"] = Value::Null,
            "partial" => {
                rate["cacheWriteByLifetime"]
                    .as_object_mut()
                    .unwrap()
                    .remove("oneHourNanoPerToken");
            }
            "unknown" => rate["cacheWriteByLifetime"]["daily"] = json!(1),
            "flat" => rate["cacheWriteNanoPerToken"] = json!(5),
            "large" => rate["cacheWriteByLifetime"]["oneHourNanoPerToken"] = json!(1_000_000_001),
            "negative" => rate["cacheWriteByLifetime"]["fiveMinuteNanoPerToken"] = json!(-1),
            _ => rate["cacheWriteByLifetime"]["oneHourNanoPerToken"] = json!("11"),
        }
        assert!(
            s.publish_price_response(SOURCE, &sign(&f, v), 200).is_err(),
            "{case}"
        );
    }
    assert_eq!(
        s.conn
            .query_row("SELECT COUNT(*) FROM signed_price_receipts", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    s.publish_price_response(SOURCE, &sign(&f, feed(1, 5, 11)), 200)
        .unwrap();
}

#[test]
fn r1311_unsigned_tables_cannot_select_split_pricing_or_replay_the_signed_shape() {
    let _f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("fixture").unwrap();
    let mut rows = feed(1, 5, 11)["rates"].clone();
    for version in ["signed:fixture:1", "operator"] {
        rows[0]["pricingVersion"] = json!(version);
        let raw = serde_json::to_vec(&rows).unwrap();
        assert!(parse_response(&raw).is_err());
        assert!(
            s.publish_price_response("https://other.invalid/", &raw, 200)
                .is_err()
        );
        let parsed: Vec<ModelPriceRate> = serde_json::from_slice(&raw).unwrap();
        assert!(s.save_pricing_table(version, &parsed, 200).is_err());
    }
}

#[test]
fn r1311_two_lifetimes_cache_reads_and_reasoning_are_priced_once_in_nano_usd() {
    let (_f, s) = setup();
    let snap = s.latest_pricing_snapshot();
    let cost = snap
        .estimate("model", [3, 7, 6, 4, 2, 1], Basis::Reported)
        .unwrap();
    assert_eq!(cost.total_nano_usd, 3 * 7 + 7 * 2 + 6 * 5 + 4 * 11 + 2 * 17);
    assert!(cost.cache_savings_known);
    assert!(!cost.used_cache_fallback);
    assert_eq!(
        snap.estimate("model", [0, 0, 0, 10, 0, 0], Basis::Reported)
            .unwrap()
            .total_nano_usd,
        110
    );
    assert_eq!(
        snap.estimate("model", [0, 0, 10, 0, 0, 0], Basis::Reported)
            .unwrap()
            .total_nano_usd,
        50
    );
    for basis in [Basis::Conflict, Basis::Total, Basis::Legacy] {
        assert!(snap.estimate("model", [0, 0, 10, 0, 0, 0], basis).is_none());
    }
    assert_eq!(
        snap.estimate("model", [0, 0, 0, 0, 0, 0], Basis::Total)
            .unwrap()
            .total_nano_usd,
        0
    );
    assert!(
        snap.estimate("model", [3, 7, 6, 4, 2, 3], Basis::Reported)
            .is_none()
    );
}

#[test]
fn r1311_unknown_lifetime_cannot_use_the_input_price_even_for_zero_or_equal_rates() {
    let tokens = TokenUsage {
        cache_write_tokens: 10,
        ..Default::default()
    };
    let mut rate: ModelPriceRate =
        serde_json::from_value(feed(1, 0, 0)["rates"][0].clone()).unwrap();
    assert!(calculate_cost(&tokens, &rate).is_none());
    assert!(calculate_with_lifetimes(&tokens, &rate, Some((6, 3))).is_none());
    assert_eq!(
        calculate_with_lifetimes(&tokens, &rate, Some((6, 4)))
            .unwrap()
            .total_nano_usd,
        0
    );
    rate.cache_write_by_lifetime = Some(CacheWriteRates {
        five_minute_nano_per_token: u128::MAX,
        one_hour_nano_per_token: 1,
    });
    assert!(calculate_with_lifetimes(&tokens, &rate, Some((6, 4))).is_none());
    assert!(calculate_with_lifetimes(&tokens, &rate, Some((1, 9))).is_none());
    rate.cache_write_nano_per_token = Some(1);
    assert!(calculate_with_lifetimes(&tokens, &rate, Some((0, 10))).is_none());
}

#[test]
fn r1311_late_lifetime_evidence_uses_original_window_and_releases_only_the_held_turn() {
    let (f, mut s) = setup();
    reserve(&mut s);
    s.upsert_measured_usage(&record(10, 0), Basis::Total, 211)
        .unwrap();
    let r = s.query_usage_summary(None, None, None, 0, 220).unwrap();
    assert_eq!(
        (
            r.estimated_records,
            r.pricing_gap_count,
            r.cache_write_price_gap_records
        ),
        (0, 1, 1)
    );
    assert_eq!(r.total_cache_write_unclassified, 10);
    finish(&mut s);
    assert_eq!(s.query_budget_status("scope").unwrap().unknown_nano, "300");
    s.publish_price_response(SOURCE, &sign(&f, feed(2, 15, 21)), 250)
        .unwrap();
    s.upsert_measured_usage(&record(6, 4), Basis::Reported, 270)
        .unwrap();
    s.reconcile_dispatch_budgets_from_ledger("dispatch", 275)
        .unwrap();
    let r = s.query_usage_summary(None, None, None, 0, 280).unwrap();
    assert_eq!(r.known_estimated_nano_usd, "74");
    assert_eq!(r.cache_write_price_gap_records, 0);
    let status = s.query_budget_status("scope").unwrap();
    assert_eq!(status.unknown_nano, "0");
    assert_eq!(status.settled_nano, "74");
    assert_eq!(status.total_committed_nano, "74");
}

#[test]
fn r1311_forged_prices_or_missing_provenance_never_settle_a_lifetime_charge() {
    for sql in [
        "UPDATE usage_records SET estimated_cost_nano='51'",
        "UPDATE usage_records SET cache_write_basis='total'",
        "UPDATE usage_records SET cache_write_basis='legacy'",
    ] {
        let (_f, mut s) = setup();
        reserve(&mut s);
        s.upsert_measured_usage(&record(10, 0), Basis::Reported, 211)
            .unwrap();
        s.conn.execute(sql, []).unwrap();
        let r = s.query_usage_summary(None, None, None, 0, 220).unwrap();
        assert_eq!(r.estimated_records, 0, "{sql}");
        assert_eq!(r.pricing_gap_count, 1, "{sql}");
        finish(&mut s);
        let st = s.query_budget_status("scope").unwrap();
        assert_eq!(st.unknown_nano, "300", "{sql}");
        assert_eq!(st.settled_nano, "0", "{sql}");
    }
}

#[test]
fn r1311_conflicts_restore_a_hold_but_keep_an_independent_provider_amount() {
    let (_f, mut s) = setup();
    reserve(&mut s);
    s.upsert_measured_usage(&record(6, 4), Basis::Reported, 211)
        .unwrap();
    s.upsert_measured_usage(&record(7, 3), Basis::Reported, 212)
        .unwrap();
    let r = s.query_usage_summary(None, None, None, 0, 220).unwrap();
    assert_eq!(
        (
            r.cache_write_conflict_records,
            r.cache_write_price_gap_records
        ),
        (1, 1)
    );
    finish(&mut s);
    assert_eq!(s.query_budget_status("scope").unwrap().unknown_nano, "300");
    let mut bill = record(10, 0);
    bill.reported_cost_nano = Some(83);
    s.upsert_measured_usage(&bill, Basis::Total, 240).unwrap();
    s.reconcile_dispatch_budgets_from_ledger("dispatch", 241)
        .unwrap();
    let r = s.query_usage_summary(None, None, None, 0, 245).unwrap();
    assert_eq!(r.known_reported_nano_usd, "83");
    assert_eq!(r.cache_write_price_gap_records, 1);
    assert_eq!(s.query_budget_status("scope").unwrap().settled_nano, "83");
}

#[test]
fn r1311_rechecking_the_signed_window_on_reopen_cannot_promote_revoked_rates() {
    let f = Fixture::new();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("history.db");
    let mut s = OrchestrationStore::open(&path, "g").unwrap();
    s.publish_price_response(SOURCE, &sign(&f, feed(1, 5, 11)), 200)
        .unwrap();
    let window = s.latest_pricing_snapshot().window_id;
    drop(s);
    let s = OrchestrationStore::open(&path, "g").unwrap();
    let price = || {
        s.reference_cost_at(
            "signed:fixture:1",
            window,
            "model",
            210,
            [0, 0, 6, 4, 0, 0],
            Basis::Reported,
        )
        .and_then(|c| c.amount())
    };
    assert_eq!(price(), Some(74));
    f.pin(1, true);
    assert_eq!(price(), None);
    f.pin(1, false);
    assert_eq!(price(), Some(74));
}
