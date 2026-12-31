use super::*;

#[test]
fn r1381_rotation_only_charges_a_new_explicit_fresh_legacy_session_once() {
    let mut store = paired(false);
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("restart.jsonl");
    let mut scan = |id: &str, timestamp: Option<i64>, now: i64| {
        let mut body = json!({
            "type":"token_count","session_id":id,"model":"gpt-5-codex",
            "info":{"total_token_usage":{"input_tokens":25,"cached_input_tokens":10,
             "output_tokens":5,"reasoning_output_tokens":2}}
        });
        if let Some(at) = timestamp {
            body["timestamp_ms"] = json!(at);
        }
        std::fs::write(&log, format!("{body}\n")).unwrap();
        let result = scan_authorized_directory(
            &mut store,
            dir.path(),
            "same-label",
            "codex",
            &AtomicBool::new(false),
            now,
        )
        .unwrap();
        assert_eq!(result.records_upserted, 1);
        let report = summary(&store, None);
        if timestamp == Some(900) {
            // The ordinary report ends at 145. The future baseline must
            // be invisible then, and still uncharged once in range.
            assert_eq!(report["codexBaselines"], 4);
            assert_eq!(report["totalTokens"], 60);
            let query = json!({
                "timezoneName":"UTC","generation":store.generation(),"dispatchAttribution":true
            });
            serde_json::to_value(store.usage_summary_for(&query, 901).unwrap()).unwrap()
        } else {
            report
        }
    };
    assert_eq!(scan("first", Some(100), 101)["totalTokens"], 30);
    let next = scan("second", Some(102), 103);
    assert_eq!(next["totalTokens"], 60);
    assert_eq!(next["codexBaselines"], 0);
    for (i, (id, at)) in [
        ("first", Some(104)),
        ("third", Some(106)),
        ("late", Some(100)),
        ("missing", None),
        ("future", Some(900)),
    ]
    .into_iter()
    .enumerate()
    {
        let report = scan(id, at, 105 + 2 * i as i64);
        assert_eq!(report["totalTokens"], 60);
        assert_eq!(report["codexBaselines"], i + 1);
    }
}

fn point(total: u64, last: u64, at: i64) -> String {
    let usage = |n| json!({"input_tokens":n,"output_tokens":0,"cached_input_tokens":0});
    let row = json!({"type":"token_count","session_id":"reused","model":"gpt-5-codex",
        "timestamp_ms":at,"info":{"total_token_usage":usage(total),"last_token_usage":usage(last)}});
    format!("{row}\n")
}

#[test]
fn r1381_evidence_stays_unpriced_and_unassigned_on_import_backfill_and_startup() {
    let mut s = paired(false);
    s.conn
        .execute("DELETE FROM sessions WHERE id='s-b'", [])
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("rollout.jsonl");
    std::fs::write(
        &log,
        point(120, 20, 101) + &point(15, 15, 102) + &point(25, 10, 103),
    )
    .unwrap();
    let scan = scan_authorized_directory(
        &mut s,
        dir.path(),
        "same-label",
        "codex",
        &AtomicBool::new(false),
        120,
    )
    .unwrap();
    assert_eq!(scan.records_upserted, 3);
    for stage in 0..3 {
        if stage == 1 {
            s.backfill_usage_dispatch_attribution("reused", "a", 125)
                .unwrap();
        } else if stage == 2 {
            s.reconcile_all_settled_dispatch_budgets(130).unwrap();
        }
        let invalid:i64=s.conn.query_row(
            "SELECT COUNT(*) FROM usage_records WHERE usage_quality IN ('ambiguous','unallocated')
             AND (dispatch_id IS NOT NULL OR pricing_version IS NOT NULL OR estimated_cost_nano IS NOT NULL
             OR price_quality!='missing_price' OR reported_cost_nano IS NOT NULL OR input_tokens!=0)",
             [],|r|r.get(0)).unwrap();
        assert_eq!(invalid, 0);
        let report = summary(&s, Some("codex_jsonl"));
        assert_eq!(report["totalTokens"], 10);
        assert_eq!(report["codexBaselines"], 1);
        assert_eq!(report["codexConflicts"], 1);
        assert_eq!(report["ambiguousCount"], 1);
        assert_eq!(report["dispatchAttribution"]["unassignedRecords"], 2);
        assert_eq!(report["dispatchAttribution"]["unassignedTokens"], 0);
        assert_eq!(report["dispatchAttribution"]["linkedTokens"], 10);
        assert_eq!(report["byModel"][0]["records"], 3);
    }
}

#[test]
fn r1381_legacy_reset_is_retained_for_audit_without_projecting_its_tokens_or_price() {
    let mut s = paired(true);
    let record = input("old", "request-a", "native-a");
    s.upsert_canonical_usage(&record, 102).unwrap();
    assert_eq!(owner(&s, "old").as_deref(), Some("a"));
    s.conn.execute("UPDATE usage_records SET usage_quality='ambiguous',correction_reason='cumulative_reset',
        price_quality='estimated_fallback',estimated_cost_nano='100' WHERE record_key='old'",[]).unwrap();
    let report = summary(&s, None);
    assert_eq!(report["codexConflicts"], 1);
    assert_eq!(report["totalTokens"], 0);
    assert_eq!(report["totalReasoning"], 0);
    assert_eq!(report["dispatchAttribution"]["disputedRecords"], 1);
    assert_eq!(report["pricingGapCount"], 1);
    for key in ["estimatedRecords", "reportedRecords", "fallbackRecords"] {
        assert_eq!(report[key], 0);
    }
    for key in ["knownEstimatedNanoUsd", "knownReportedNanoUsd"] {
        assert_eq!(report[key], "0");
    }
    let row:(i64,String,String)=s.conn.query_row(
        "SELECT input_tokens,estimated_cost_nano,dispatch_id FROM usage_records WHERE record_key='old'",[],
        |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(row, (10, "100".into(), "a".into()));
}

#[test]
fn r1381_corruption_requires_a_new_boundary_before_increments_resume() {
    let mut s = paired(false);
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("rollout.jsonl");
    let interrupted = point(20, 20, 100)
        + &point(40, 20, 102).replace("\"input_tokens\":40", "\"input_tokens\":-1");
    std::fs::write(&log, &interrupted).unwrap();
    let cancel = AtomicBool::new(false);
    let scan =
        scan_authorized_directory(&mut s, dir.path(), "same-label", "codex", &cancel, 120).unwrap();
    assert_eq!(
        (scan.records_upserted, scan.malformed_lines_skipped),
        (1, 1)
    );
    std::fs::write(
        &log,
        interrupted + &point(90, 50, 103) + &point(100, 10, 104),
    )
    .unwrap();
    let scan =
        scan_authorized_directory(&mut s, dir.path(), "same-label", "codex", &cancel, 130).unwrap();
    assert_eq!(scan.records_upserted, 2);
    let report = summary(&s, None);
    assert_eq!(report["totalTokens"], 30);
    assert_eq!(report["codexBaselines"], 1);
    assert_eq!(report["codexConflicts"], 0);
    assert_eq!(report["dailyBuckets"][0]["totalTokens"], 30);
    assert_eq!(report["byModel"][0]["totalTokens"], 30);
    assert_eq!(report["bySource"][0]["totalTokens"], 30);
}
