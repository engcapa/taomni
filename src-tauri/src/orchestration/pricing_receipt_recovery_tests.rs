//! Original local observations and later retransmission by the test issuer.
use super::*;

fn recovery(f: &Fixture, replacement: Value) -> Vec<u8> {
    let mut body: Value = serde_json::from_slice(&f.body(4, 1000)).unwrap();
    let mut payload: Value = serde_json::from_str(body["payload"].as_str().unwrap()).unwrap();
    payload["restoreReceipt"] = replacement;
    let payload = payload.to_string();
    let sig = f.0.sign(&[DOMAIN, payload.as_bytes()].concat());
    body["payload"] = json!(payload);
    body["signatureHex"] = json!(hex::encode(sig.to_bytes()));
    serde_json::to_vec(&body).unwrap()
}

fn retransmit(f: &Fixture) -> Vec<u8> {
    recovery(
        f,
        json!({"sequence":2,"envelope":String::from_utf8(f.body(2, 20)).unwrap()}),
    )
}

fn missing(f: &Fixture, s: &mut OrchestrationStore) {
    for sequence in 1..=3 {
        s.publish_price_response(
            SOURCE,
            &f.body(sequence, sequence as u64 * 10),
            sequence * 100,
        )
        .unwrap();
    }
    // Simulate an incomplete restore. Normal deletes are prohibited.
    s.conn
        .execute_batch(
            "DROP TRIGGER retain_signed_price_receipts;
         DELETE FROM signed_price_receipts WHERE sequence=2;",
        )
        .unwrap();
    assert!(!verified(s));
}

fn verified(s: &OrchestrationStore) -> bool {
    s.pricing_snapshot_for_observation("signed:fixture:2", Some(2))
        .is_some_and(|p| p.is_verified())
}

fn repaired(s: &OrchestrationStore) -> i64 {
    s.conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE policy='usage.pricing.restored.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn r1776_a_reissued_original_survives_reopen_and_cannot_refresh_an_old_window() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("receipt.sqlite");
    let mut s = OrchestrationStore::open(&db, "restore").unwrap();
    missing(&f, &mut s);
    drop(s);
    let mut s = OrchestrationStore::open(&db, "restore").unwrap();
    let current = retransmit(&f);
    for now in [400, 410] {
        assert_eq!(
            s.publish_price_response(SOURCE, &current, now).unwrap(),
            ("signed:fixture:4".into(), 1)
        );
        assert_eq!(repaired(&s), 1);
        assert!(verified(&s));
    }
    drop(s);
    let s = OrchestrationStore::open(&db, "restore").unwrap();
    assert_eq!(s.latest_pricing_snapshot().window_id, Some(5));
    assert_eq!(s.latest_pricing_snapshot().version, "signed:fixture:4");
    let previous = s
        .pricing_snapshot_for_observation("signed:fixture:2", Some(2))
        .unwrap();
    assert!(previous.is_verified());
    assert!(!previous.valid_at(199));
    assert!(previous.valid_at(200));
    assert!(!previous.valid_at(600));
    assert_eq!(
        s.reference_cost_at(
            "signed:fixture:2",
            Some(2),
            "model",
            201,
            [1, 0, 0, 0, 1, 0],
            Basis::Total
        )
        .and_then(|v| v.amount()),
        Some(37)
    );
    f.pin(3, false);
    assert!(!verified(&s));
    assert!(s.latest_pricing_snapshot().is_verified());
}

#[test]
fn r1777_a_missing_or_changed_original_cannot_be_recreated_from_the_rate_or_the_new_feed() {
    for damage in [
        "DELETE FROM audit_log WHERE created_at=200",
        "UPDATE audit_log SET result='other' WHERE created_at=200",
        "UPDATE audit_log SET actor='other' WHERE created_at=200",
        "UPDATE audit_log SET created_at=201 WHERE created_at=200",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE created_at=200",
        "DROP TRIGGER usage_pricing_version_no_update;
         UPDATE usage_pricing_table SET rates_json=rates_json||' ' WHERE fetched_at_ms=200",
        "DROP TRIGGER usage_pricing_window_no_update;
         UPDATE usage_pricing_windows SET stale_after_ms=599 WHERE id=2",
        "DROP TRIGGER usage_pricing_window_no_delete;
         DELETE FROM usage_pricing_windows WHERE id=2",
    ] {
        let f=Fixture::new();
        let mut s=OrchestrationStore::open_in_memory("invalid").unwrap();
        missing(&f,&mut s);
        s.conn.execute_batch(damage).unwrap();
        assert!(s.publish_price_response(SOURCE,&retransmit(&f),400).is_err(), "{damage}");
        assert_eq!(repaired(&s),0);
        assert!(!verified(&s));
        assert_eq!(s.latest_pricing_snapshot().window_id,Some(3));
    }
}

#[test]
fn r1777_only_the_signed_exact_bytes_from_a_still_trusted_older_edition_qualify() {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("reissue").unwrap();
    missing(&f, &mut s);
    let exact = String::from_utf8(f.body(2, 20)).unwrap();
    for altered in [
        Value::Null,
        json!({"sequence":4,"envelope":exact}),
        json!({"sequence":2,"envelope":exact,"pin":"injected"}),
        json!({"sequence":2,"envelope":format!("{exact} ")}),
        json!({"sequence":2,"envelope":String::from_utf8(f.body(2,21)).unwrap()}),
        json!({"sequence":2,"envelope":String::from_utf8(f.body(1,10)).unwrap()}),
    ] {
        assert!(
            s.publish_price_response(SOURCE, &recovery(&f, altered), 400)
                .is_err()
        );
        assert!(!verified(&s));
    }
    f.pin(3, false); // today's feed is valid, but not the older receipt
    assert!(
        s.publish_price_response(SOURCE, &retransmit(&f), 400)
            .is_err()
    );
    f.pin(1, false);
    assert_eq!(repaired(&s), 0);
    assert_eq!(s.latest_pricing_snapshot().window_id, Some(3));
    s.publish_price_response(SOURCE, &retransmit(&f), 400)
        .unwrap();
    s.conn
        .execute("DELETE FROM signed_price_receipts WHERE sequence=2", [])
        .unwrap();
    assert!(
        s.publish_price_response(SOURCE, &retransmit(&f), 410)
            .is_err()
    );
    assert_eq!(repaired(&s), 1);
    assert!(!verified(&s));
}

#[test]
fn r1778_recovery_and_the_new_price_commit_or_roll_back_as_one_refresh() {
    for trigger in [
        "CREATE TRIGGER reject_restore BEFORE INSERT ON audit_log WHEN NEW.decision='restored'
         BEGIN SELECT RAISE(ABORT,'restore'); END;",
        "CREATE TRIGGER ignore_original BEFORE INSERT ON audit_log WHEN NEW.decision='verified'
         BEGIN SELECT RAISE(IGNORE); END;",
        "CREATE TRIGGER reject_current BEFORE INSERT ON signed_price_receipts WHEN NEW.sequence=4
         BEGIN SELECT RAISE(ABORT,'latest'); END;",
    ] {
        let f = Fixture::new();
        let mut s = OrchestrationStore::open_in_memory("rollback").unwrap();
        missing(&f, &mut s);
        s.conn.execute_batch(trigger).unwrap();
        assert!(
            s.publish_price_response(SOURCE, &retransmit(&f), 400)
                .is_err()
        );
        assert_eq!(repaired(&s), 0);
        assert!(!verified(&s));
        assert_eq!(s.latest_pricing_snapshot().window_id, Some(3));
    }
}

#[test]
fn r1778_no_import_into_a_fresh_profile_or_unsigned_downgrade_on_a_broken_pointer() {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("fresh").unwrap();
    s.publish_price_response(SOURCE, &retransmit(&f), 400)
        .unwrap();
    assert_eq!(s.latest_pricing_snapshot().window_id, Some(1));
    assert_eq!(repaired(&s), 0);
    assert!(s.pricing_snapshot_for_version("signed:fixture:2").is_none());
    s.conn
        .execute_batch(
            "DROP TRIGGER retain_signed_price_receipts; DELETE FROM signed_price_receipts;",
        )
        .unwrap();
    assert!(
        s.publish_price_response(SOURCE, &f.body(3, 90), 410)
            .is_err()
    );
    let unsigned =
        serde_json::to_vec(&super::super::super::pricing_table::default_pricing_rates()).unwrap();
    assert!(
        s.publish_price_response("https://other.invalid/", &unsigned, 410)
            .is_err()
    );
    assert_eq!(s.latest_pricing_snapshot().window_id, Some(1));
    assert!(!s.latest_pricing_snapshot().is_verified());
}

fn meter(
    key: &str,
    source: &str,
    observed_at_ms: i64,
) -> crate::orchestration::usage_ledger::CanonicalUsageInput {
    crate::orchestration::usage_ledger::CanonicalUsageInput {
        record_key: key.into(),
        source_kind: source.into(),
        provider_instance: if source == "codex_jsonl" {
            "codex"
        } else {
            "claude-code"
        }
        .into(),
        account_scope: key.into(),
        session_id: format!("session-{key}"),
        turn_id: Some("turn".into()),
        request_id: Some(format!("request-{key}")),
        dispatch_id: None,
        category: "primary".into(),
        model: "model".into(),
        non_cached_input: 1,
        cache_read: 0,
        cache_write_5m: 0,
        cache_write_1h: 0,
        output: 1,
        reasoning: 0,
        usage_quality: "confirmed".into(),
        reported_cost_nano: None,
        observed_at_ms,
        correction_reason: None,
    }
}

#[test]
fn r2546_historical_floor_does_not_borrow_the_current_issuer_for_filtered_known_totals() {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("history").unwrap();
    for (sequence, key, source, read, reported) in [
        (1, "old", "codex_jsonl", 0, Some(71)),
        (2, "cache", "codex_jsonl", 1, None),
        (3, "new", "claude_jsonl", 0, None),
    ] {
        let at = sequence * 100;
        s.publish_price_response(SOURCE, &f.body(sequence, sequence as u64 * 10), at)
            .unwrap();
        let mut row = meter(key, source, at + 10);
        row.cache_read = read;
        row.reported_cost_nano = reported;
        s.upsert_canonical_usage(&row, at + 10).unwrap();
    }
    let summary = |from, to, source| s.query_usage_summary(from, to, source, 0, 330).unwrap();
    let full = summary(None, None, None);
    assert_eq!(full.known_estimated_nano_usd, "131");
    assert_eq!(
        (
            full.estimated_records,
            full.fallback_records,
            full.pricing_gap_count
        ),
        (3, 1, 0)
    );
    f.pin(3, false);
    let mixed = summary(None, None, None);
    assert!(!mixed.pricing_unverified);
    assert_eq!(mixed.known_estimated_nano_usd, "47");
    assert_eq!(mixed.known_reported_nano_usd, "71");
    assert_eq!(
        (
            mixed.estimated_records,
            mixed.fallback_records,
            mixed.pricing_gap_count
        ),
        (1, 0, 2)
    );
    assert_eq!(mixed.daily_buckets[0]["estimatedNanoUsd"], "47");
    assert_eq!(mixed.by_model[0]["estimatedNanoUsd"], "47");
    assert_eq!(mixed.by_model[0]["pricingGaps"], 2);
    assert_eq!(mixed.total_tokens, full.total_tokens);
    for old in [
        summary(None, None, Some("codex_jsonl")),
        summary(Some(110), Some(210), None),
    ] {
        assert_eq!(old.known_estimated_nano_usd, "0");
        assert_eq!(old.known_reported_nano_usd, "71");
        assert_eq!(
            (
                old.estimated_records,
                old.fallback_records,
                old.pricing_gap_count
            ),
            (0, 0, 2)
        );
        assert_eq!(old.total_tokens, 5);
    }
    assert_eq!(
        summary(None, None, Some("claude_jsonl")).known_estimated_nano_usd,
        "47"
    );
    f.pin(1, false);
    assert_eq!(summary(None, None, None).known_estimated_nano_usd, "131");
}

#[test]
fn r2547_retransmitted_original_recovers_only_its_own_window_and_amount() {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("reissue").unwrap();
    for sequence in 1..=3 {
        s.publish_price_response(
            SOURCE,
            &f.body(sequence, sequence as u64 * 10),
            sequence * 100,
        )
        .unwrap();
        if sequence == 2 {
            s.upsert_canonical_usage(&meter("known", "codex_jsonl", 210), 210)
                .unwrap();
        }
    }
    let read = |s: &OrchestrationStore| {
        s.query_usage_summary(None, None, None, 0, 430)
            .unwrap()
            .known_estimated_nano_usd
    };
    assert_eq!(read(&s), "37");
    // Incomplete recovery fixture. Never edit a live receipt or disable its guards.
    s.conn
        .execute_batch(
            "DROP TRIGGER retain_signed_price_receipts;
        DELETE FROM signed_price_receipts WHERE sequence=2;",
        )
        .unwrap();
    assert_eq!(read(&s), "0");
    s.publish_price_response(SOURCE, &retransmit(&f), 400)
        .unwrap();
    assert_eq!(read(&s), "37");
    s.conn
        .execute("UPDATE usage_records SET pricing_window_id=3", [])
        .unwrap();
    assert_eq!(read(&s), "0");
}

#[test]
fn r2548_correction_after_revocation_cannot_relabel_signed_rates_as_operator_estimates() {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("correction").unwrap();
    s.publish_price_response(SOURCE, &f.body(1, 10), 100)
        .unwrap();
    let mut row = meter("corrected", "codex_jsonl", 110);
    s.upsert_canonical_usage(&row, 110).unwrap();
    f.pin(1, true);
    row.non_cached_input = 2;
    s.upsert_canonical_usage(&row, 140).unwrap();
    let (quality, recorded): (String, String) = s
        .conn
        .query_row(
            "SELECT price_quality,estimated_cost_nano FROM usage_records",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (quality.as_str(), recorded.as_str()),
        ("unverified_price", "37")
    );
    let report = s.query_usage_summary(None, None, None, 0, 150).unwrap();
    assert_eq!(
        (
            report.total_tokens,
            report.estimated_records,
            report.pricing_gap_count
        ),
        (3, 0, 1)
    );
    assert_eq!(report.known_estimated_nano_usd, "0");
}

#[test]
fn r2549_retained_signed_fallback_estimates_need_their_own_evidence_even_when_stale() {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("stale").unwrap();
    s.publish_price_response(SOURCE, &f.body(1, 10), 100)
        .unwrap();
    let mut family = meter("family", "codex_jsonl", 120);
    family.model = "model-variant".into();
    s.upsert_canonical_usage(&family, 120).unwrap();
    s.upsert_canonical_usage(&meter("late", "codex_jsonl", 610), 610)
        .unwrap();
    let read = |s: &OrchestrationStore| s.query_usage_summary(None, None, None, 0, 620).unwrap();
    let original = read(&s);
    assert_eq!(original.known_estimated_nano_usd, "54");
    assert_eq!(
        (original.estimated_records, original.pricing_gap_count),
        (2, 2)
    );
    s.conn
        .execute(
            "UPDATE usage_records SET estimated_cost_nano='28' WHERE record_key='late'",
            [],
        )
        .unwrap();
    assert_eq!(read(&s).known_estimated_nano_usd, "27");
    f.pin(1, true);
    let revoked = read(&s);
    assert_eq!(revoked.known_estimated_nano_usd, "0");
    assert_eq!(
        (revoked.estimated_records, revoked.pricing_gap_count),
        (0, 2)
    );
}

#[path = "pricing_receipt_cutover_tests.rs"]
mod cutover;
