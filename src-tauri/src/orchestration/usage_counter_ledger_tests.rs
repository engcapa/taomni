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

fn rollout(turn: &str, key: Option<&str>) -> String {
    let usage = json!({"input_tokens":100,"cached_input_tokens":40,"cache_write_input_tokens":60,
        "output_tokens":10,"reasoning_output_tokens":5,"total_tokens":110});
    let meta = json!({"type":"session_meta","payload":{"id":"reused"}});
    let context = json!({"type":"turn_context","payload":{"turn_id":turn,"model":"gpt-5-codex"}});
    let at = "1970-01-01T00:00:00.101Z";
    let entry = if let Some(request) = key {
        json!({"timestamp":at,"type":"token_usage_record","payload":{
            "thread_id":"reused","session_id":"process","turn_id":turn,"response_id":request,
            "model":"gpt-5-codex","usage":usage,"turn_token_usage":usage,"thread_token_usage":usage}})
    } else {
        json!({"timestamp":at,"type":"event_msg","payload":{"type":"token_count","info":{
            "total_token_usage":usage,"last_token_usage":usage}}})
    };
    format!("{meta}\n{context}\n{entry}\n")
}

fn import_event(
    s: &mut OrchestrationStore,
    path: &std::path::Path,
    name: &str,
    turn: &str,
    request: Option<&str>,
) {
    std::fs::write(path.join(name), rollout(turn, request)).unwrap();
    let report =
        scan_authorized_directory(s, path, "same-label", "codex", &AtomicBool::new(false), 120)
            .unwrap();
    assert_eq!(
        (report.records_upserted, report.malformed_lines_skipped),
        (1, 0)
    );
}

#[test]
fn r1391_anonymous_updates_show_token_evidence_without_attaching_a_dispatch_or_amount() {
    let mut s = paired(true);
    let dir = tempfile::tempdir().unwrap();
    import_event(&mut s, dir.path(), "one.jsonl", "native-a", None);
    s.reconcile_all_settled_dispatch_budgets(130).unwrap();
    let report = summary(&s, Some("codex_jsonl"));
    assert_eq!(report["codexSnapshots"], 1);
    assert_eq!(report["totalTokens"], 110);
    assert_eq!(report["totalCacheWriteUnclassified"], 60);
    assert_eq!(report["pricingGapCount"], 1);
    assert_eq!(report["estimatedRecords"], 0);
    assert_eq!(report["reportedRecords"], 0);
    assert_eq!(report["dispatchAttribution"]["unassignedTokens"], 110);
    let saved: i64 = s
        .conn
        .query_row(
            "SELECT COUNT(*) FROM usage_records WHERE dispatch_id IS NULL
        AND pricing_version IS NULL AND estimated_cost_nano IS NULL AND usage_quality='snapshot'
        AND turn_id='native-a' AND request_id IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(saved, 1);
}

#[test]
fn r1391_exact_responses_win_in_either_order_without_mutating_the_earlier_evidence() {
    for earlier in [false, true] {
        let mut s = paired(true);
        let dir = tempfile::tempdir().unwrap();
        let a = Some("request-a");
        import_event(
            &mut s,
            dir.path(),
            "one.jsonl",
            "native-a",
            if earlier { a } else { None },
        );
        import_event(
            &mut s,
            dir.path(),
            "two.jsonl",
            "native-a",
            if earlier { None } else { a },
        );
        let report = summary(&s, None);
        assert_eq!(report["totalTokens"], 110);
        assert_eq!(report["codexSnapshots"], 0);
        assert_eq!(report["bySource"][0]["records"], 1);
        assert_eq!(report["dispatchAttribution"]["linkedTokens"], 110);
        assert_eq!(
            owner(&s, "codex:same-label:reused:request-a").as_deref(),
            Some("a")
        );
        assert_eq!(
            s.conn
                .query_row("SELECT COUNT(*) FROM usage_records", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            2
        );
        // An exact observation in A must not suppress B.
        import_event(&mut s, dir.path(), "third.jsonl", "native-b", None);
        let next = summary(&s, Some("codex_jsonl"));
        assert_eq!(next["totalTokens"], 220);
        assert_eq!(next["codexSnapshots"], 1);
        assert_eq!(next["dispatchAttribution"]["unassignedTokens"], 110);
    }
}

#[test]
fn r1391_copies_of_anonymous_history_are_not_guessed_to_be_independent_turns() {
    let mut s = paired(false);
    let dir = tempfile::tempdir().unwrap();
    import_event(&mut s, dir.path(), "one.jsonl", "turn", None);
    import_event(&mut s, dir.path(), "again.jsonl", "turn", None);
    let report = summary(&s, None);
    assert_eq!(report["codexSnapshots"], 0);
    assert_eq!(report["codexConflicts"], 2);
    assert_eq!(report["totalTokens"], 0);
    assert_eq!(report["pricingGapCount"], 2);
    import_event(
        &mut s,
        dir.path(),
        "other.jsonl",
        "turn",
        Some("response-1"),
    );
    assert_eq!(summary(&s, None)["totalTokens"], 110);
    assert_eq!(summary(&s, None)["codexConflicts"], 0);
}

#[test]
fn r1391_realtime_authority_shadows_anonymous_turn_only_in_its_own_account() {
    let mut s = paired(true);
    let dir = tempfile::tempdir().unwrap();
    import_event(&mut s, dir.path(), "one.jsonl", "native-a", None);
    let mut rt = input("rt:1", "request-a", "native-a");
    rt.source_kind = "realtime_provisional".into();
    rt.usage_quality = "provisional".into();
    rt.account_scope = "different".into();
    s.upsert_canonical_usage(&rt, 125).unwrap();
    assert_eq!(summary(&s, None)["totalTokens"], 130);
    rt.account_scope = "same-label".into();
    rt.record_key = "rt:2".into();
    rt.dispatch_id = Some("a".into());
    s.upsert_canonical_usage(&rt, 126).unwrap();
    assert_eq!(summary(&s, None)["totalTokens"], 40);
    assert_eq!(summary(&s, Some("codex_jsonl"))["totalTokens"], 0);
    assert_eq!(summary(&s, Some("realtime_provisional"))["totalTokens"], 40);
}
