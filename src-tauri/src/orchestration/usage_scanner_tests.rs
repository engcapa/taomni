use super::*;
use std::io::Write;

#[test]
fn scanner_handles_claude_dedupe_half_lines_codex_deltas_fork_suppression_and_rotation() {
    let dir = tempfile::tempdir().unwrap();
    let scan_dir = dir.path().join("transcripts");
    std::fs::create_dir_all(&scan_dir).unwrap();
    let claude_log = scan_dir.join("claude.jsonl");
    let codex_log = scan_dir.join("codex.jsonl");

    // Claude log: duplicate streaming snapshots + <synthetic> skip + advisor + trailing half-line!
    let part1 = concat!(
        r#"{"sessionId":"s1","requestId":"r1","timestampMs":1700000000000,"message":{"id":"m1","model":"claude-sonnet-4","usage":{"input_tokens":100,"cache_read_input_tokens":20,"cache_creation_input_tokens":5,"output_tokens":8}}}"#,
        "\n",
        r#"{"sessionId":"s1","requestId":"r1","timestampMs":1700000000500,"message":{"id":"m1","model":"claude-sonnet-4","usage":{"input_tokens":100,"cache_read_input_tokens":20,"cache_creation_input_tokens":4,"output_tokens":12,"advisor_usage":{"model":"claude-opus-4","input_tokens":10,"output_tokens":5}}}}"#,
        "\n",
        r#"{"sessionId":"s1","requestId":"rsyn","timestampMs":1700000000600,"message":{"id":"msyn","model":"<synthetic>","usage":{"input_tokens":999,"output_tokens":999}}}"#,
        "\n",
        r#"{"sessionId":"s1","requestId":"r2","timestampMs":1700000001000,"message":{"id":"m2","model":"claude-sonnet-4""#
    );
    std::fs::write(&claude_log, part1).unwrap();

    // Codex log: cumulative deltas + fork-copy suppression + response_id dedupe.
    let codex_lines = concat!(
        r#"{"type":"token_count","session_id":"cx1","timestamp_ms":1700000002000,"info":{"total_token_usage":{"input_tokens":500,"cached_input_tokens":100,"output_tokens":50,"reasoning_output_tokens":20}}}"#,
        "\n",
        r#"{"type":"token_count","session_id":"cx1","timestamp_ms":1700000003000,"info":{"total_token_usage":{"input_tokens":800,"cached_input_tokens":200,"output_tokens":90,"reasoning_output_tokens":35}}}"#,
        "\n",
        r#"{"copied_from_fork":true,"response_id":"fork-ignore","usage":{"input_tokens":9999,"output_tokens":9999}}"#,
        "\n",
        r#"{"response_id":"resp-1","session_id":"cx1","timestamp_ms":1700000004000,"usage":{"input_tokens":200,"cached_input_tokens":50,"output_tokens":30,"reasoning_output_tokens":10}}"#,
        "\n"
    );
    std::fs::write(&codex_log, codex_lines).unwrap();

    let mut store = OrchestrationStore::open_in_memory("gen-usage").unwrap();
    let cancel = AtomicBool::new(false);
    let r1 = scan_authorized_directory(
        &mut store,
        &scan_dir,
        "acct-1",
        "auto",
        &cancel,
        1_700_000_010_000,
    )
    .unwrap();
    assert_eq!(r1.partial_lines_deferred, 1);

    // Append rest of half-line -> scanned cleanly on next pass without duplicating earlier lines.
    let mut fh = std::fs::OpenOptions::new()
        .append(true)
        .open(&claude_log)
        .unwrap();
    writeln!(
        fh,
        r#","usage":{{"input_tokens":50,"output_tokens":10}}}}}}"#
    )
    .unwrap();
    let r2 = scan_authorized_directory(
        &mut store,
        &scan_dir,
        "acct-1",
        "auto",
        &cancel,
        1_700_000_020_000,
    )
    .unwrap();
    assert_eq!(r2.partial_lines_deferred, 0);
    assert_eq!(r2.records_upserted, 1);

    // Verify exact totals:
    // Claude r1 primary: nc=100, cr=20, cw=5, out=12 -> 137; advisor: 10+5=15; r2: 50+10=60.
    // Codex cum1: nc=400, cr=100, out=50; cum2 delta: nc=200, cr=100, out=40; resp-1: nc=150, cr=50, out=30.
    // Total non_cached_input = 100+10+50+400+200+150 = 910; cache_read = 20+100+100+50 = 270; cw=5; out=12+5+10+50+40+30=147.
    // Reasoning (35+10=45) is NOT added on top of output!
    let summary = store
        .query_usage_summary(None, None, None, 480, 1_700_000_030_000)
        .unwrap();
    assert_eq!(summary.total_non_cached_input, 910);
    assert_eq!(summary.total_cache_read, 270);
    assert_eq!(summary.total_cache_write, 5);
    assert_eq!(summary.total_output, 147);
    assert_eq!(summary.total_reasoning, 45);
    assert_eq!(summary.total_tokens, 910 + 270 + 5 + 147);
    assert_eq!(summary.advisor_record_count, 1);
}

#[test]
fn cr17_persists_codex_line_no_across_incremental_scans_rotation_and_reconciles_provisional() {
    let dir = tempfile::tempdir().unwrap();
    let scan_dir = dir.path().join("inc");
    std::fs::create_dir_all(&scan_dir).unwrap();
    let codex_log = scan_dir.join("codex-inc.jsonl");
    let claude_log = scan_dir.join("claude-reconcile.jsonl");

    // Pass 1: 1st cumulative line.
    std::fs::write(
            &codex_log,
            concat!(
                r#"{"type":"token_count","session_id":"cx-inc","timestamp_ms":1700000001000,"info":{"total_token_usage":{"input_tokens":100,"cached_input_tokens":20,"output_tokens":10,"reasoning_output_tokens":0}}}"#,
                "\n"
            ),
        )
        .unwrap();
    let mut store = OrchestrationStore::open_in_memory("gen-cr17").unwrap();
    let cancel = AtomicBool::new(false);
    let p1 = scan_authorized_directory(
        &mut store,
        &scan_dir,
        "acct",
        "codex",
        &cancel,
        1_700_000_002_000,
    )
    .unwrap();
    assert_eq!(p1.records_upserted, 1);

    // Pass 2: incremental append — line_no MUST continue at 2 (not reset to 1 and overwrite line 1!).
    let mut fh = std::fs::OpenOptions::new()
        .append(true)
        .open(&codex_log)
        .unwrap();
    writeln!(
            fh,
            r#"{{"type":"token_count","session_id":"cx-inc","timestamp_ms":1700000003000,"info":{{"total_token_usage":{{"input_tokens":250,"cached_input_tokens":50,"output_tokens":30,"reasoning_output_tokens":5}}}}}}"#
        )
        .unwrap();
    drop(fh);
    let p2 = scan_authorized_directory(
        &mut store,
        &scan_dir,
        "acct",
        "codex",
        &cancel,
        1_700_000_004_000,
    )
    .unwrap();
    assert_eq!(p2.records_upserted, 1);

    // Pass 3: file truncated/rotated with different prefix -> generation increments to 2, no collision!
    std::fs::write(
            &codex_log,
            concat!(
                r#"{"type":"token_count","session_id":"cx-rot","timestamp_ms":1700000005000,"info":{"total_token_usage":{"input_tokens":50,"cached_input_tokens":0,"output_tokens":10,"reasoning_output_tokens":0}}}"#,
                "\n"
            ),
        )
        .unwrap();
    let p3 = scan_authorized_directory(
        &mut store,
        &scan_dir,
        "acct",
        "codex",
        &cancel,
        1_700_000_006_000,
    )
    .unwrap();
    assert_eq!(p3.records_upserted, 1);

    // Realtime provisional row followed by confirmed Claude JSONL for same (session, request_id)
    // MUST reconcile into ONE confirmed row (zero double-counting!).
    store
        .upsert_canonical_usage(
            &CanonicalUsageInput {
                record_key: "rt:s-rec:req-99".into(),
                source_kind: "realtime_provisional".into(),
                provider_instance: "claude-code".into(),
                account_scope: "acct".into(),
                model: "claude-sonnet-4".into(),
                session_id: "s-rec".into(),
                turn_id: None,
                request_id: Some("req-99".into()),
                dispatch_id: Some("d-1".into()),
                category: "primary".into(),
                non_cached_input: 100,
                cache_read: 10,
                cache_write_5m: 0,
                cache_write_1h: 0,
                output: 20,
                reasoning: 0,
                usage_quality: "provisional".into(),
                reported_cost_nano: None,
                observed_at_ms: 1_700_000_007_000,
                correction_reason: None,
            },
            1_700_000_007_000,
        )
        .unwrap();
    std::fs::write(
            &claude_log,
            concat!(
                r#"{"sessionId":"s-rec","requestId":"req-99","timestampMs":1700000007500,"message":{"id":"m99","model":"claude-sonnet-4","usage":{"input_tokens":120,"cache_read_input_tokens":15,"output_tokens":25}}}"#,
                "\n"
            ),
        )
        .unwrap();
    scan_authorized_directory(
        &mut store,
        &scan_dir,
        "acct",
        "auto",
        &cancel,
        1_700_000_008_000,
    )
    .unwrap();

    let summary = store
        .query_usage_summary(None, None, None, 0, 1_700_000_009_000)
        .unwrap();
    // Codex pass1 (80+20+10=110) + pass2 delta (120+30+20=170) + pass3 rotated (50+10=60) = 340
    // Reconciled Claude (120+15+25=160) counted ONCE (NOT 130+160=290!)
    assert_eq!(summary.total_tokens, 340 + 160);
    let rt_remaining: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM usage_records WHERE source_kind = 'realtime_provisional'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rt_remaining, 0);
}

fn rollout(thread: &str, response: &str) -> serde_json::Value {
    serde_json::json!({"timestamp":"2026-01-01T00:00:00Z","type":"token_usage_record",
        "payload":{"thread_id":thread,"session_id":"process","turn_id":"turn","response_id":response,
            "model":"gpt-5-codex","usage":{"input_tokens":100,"cached_input_tokens":40,
                "cache_write_input_tokens":60,"output_tokens":10,"reasoning_output_tokens":5,"total_tokens":110},
            "turn_token_usage":{"input_tokens":2000,"output_tokens":300},
            "thread_token_usage":{"input_tokens":8000,"output_tokens":900}}})
}

const ROLLOUT_NOW: i64 = 1_767_225_605_000;
fn scan_rollouts(
    store: &mut OrchestrationStore,
    path: &std::path::Path,
    scope: &str,
) -> ScanReport {
    scan_authorized_directory(
        store,
        path,
        scope,
        "auto",
        &AtomicBool::new(false),
        ROLLOUT_NOW,
    )
    .unwrap()
}

#[test]
fn r1371_incremental_context_includes_only_model_and_ids_even_with_partial_response() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("rollout.jsonl");
    let mut store = OrchestrationStore::open_in_memory("gen-usage").unwrap();
    let mut entry = rollout("thread", "resp_1");
    entry["payload"]["model"] = Value::Null;
    let raw = entry.to_string();
    let context = serde_json::json!({"type":"turn_context","payload":{"turn_id":"turn","model":"gpt-5-codex",
        "cwd":"/private","instructions":"private","tools":[{"name":"private"}]}});
    std::fs::write(
        &log,
        format!(
            "{}\n{}\n{}",
            r#"{"type":"session_meta","payload":{"id":"thread"}}"#,
            context,
            &raw[..120]
        ),
    )
    .unwrap();
    let first = scan_rollouts(&mut store, dir.path(), "acct");
    assert_eq!(
        (first.partial_lines_deferred, first.records_upserted),
        (1, 0)
    );
    let cursor: String = store
        .conn
        .query_row(
            "SELECT last_cumulative_json FROM usage_scan_cursors",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(cursor.contains("gpt-5-codex"));
    assert!(!cursor.contains("private"));
    let mut file = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
    writeln!(file, "{}", &raw[120..]).unwrap();
    drop(file);
    let second = scan_rollouts(&mut store, dir.path(), "acct");
    assert_eq!(
        (
            second.partial_lines_deferred,
            second.records_upserted,
            second.malformed_lines_skipped
        ),
        (0, 1, 0)
    );
    assert_eq!(
        scan_rollouts(&mut store, dir.path(), "acct").records_upserted,
        0
    );
    let summary = store
        .query_usage_summary(None, None, None, 0, ROLLOUT_NOW)
        .unwrap();
    assert_eq!(summary.total_tokens, 110);
    assert_eq!(summary.total_reasoning, 5);
    assert_eq!(summary.total_non_cached_input, 0);
    assert_eq!(summary.total_cache_read, 40);
    assert_eq!(summary.total_cache_write_unclassified, 60);
    assert_eq!(summary.total_cache_write_one_hour, 0);
}

#[test]
fn r1371_live_then_confirmed_and_duplicate_files_reconcile_within_one_account_only() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = OrchestrationStore::open_in_memory("gen-usage").unwrap();
    let entry = rollout("thread", "resp_1");
    let mut provisional = parse_codex_jsonl_entry(
        &entry,
        "acct",
        "file",
        1,
        1,
        &mut Default::default(),
        ROLLOUT_NOW,
    )
    .unwrap()
    .remove(0);
    provisional.source_kind = "realtime_provisional".into();
    provisional.usage_quality = "provisional".into();
    provisional.record_key = "rt:dispatch:resp_1".into();
    provisional.dispatch_id = Some("dispatch".into());
    store
        .upsert_canonical_usage(&provisional, ROLLOUT_NOW)
        .unwrap();
    for name in ["primary.jsonl", "copy.jsonl"] {
        std::fs::write(dir.path().join(name), format!("{entry}\n")).unwrap();
    }
    assert_eq!(
        scan_rollouts(&mut store, dir.path(), "acct").malformed_lines_skipped,
        0
    );
    let counts:(i64,i64)=store.conn.query_row(
        "SELECT COUNT(*),SUM(source_kind='codex_jsonl' AND usage_quality='confirmed' AND dispatch_id='dispatch'
        AND turn_id='turn' AND session_id='thread' AND request_id='resp_1') FROM usage_records",[],
        |r|Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!(counts, (1, 1));
    assert_eq!(
        store
            .query_usage_summary(None, None, None, 0, ROLLOUT_NOW)
            .unwrap()
            .total_tokens,
        110
    );
    scan_rollouts(&mut store, dir.path(), "other");
    assert_eq!(
        store
            .query_usage_summary(None, None, None, 0, ROLLOUT_NOW)
            .unwrap()
            .total_tokens,
        220
    );
    let assigned:i64=store.conn.query_row("SELECT COUNT(*) FROM usage_records WHERE account_scope='other' AND dispatch_id IS NOT NULL",[],|r|r.get(0)).unwrap();
    assert_eq!(assigned, 0);
}

#[test]
fn r1371_bad_response_does_not_poison_later_rows_or_promote_a_fork_parent() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = OrchestrationStore::open_in_memory("gen-usage").unwrap();
    let mut wrong = rollout("child", "bad");
    wrong["payload"]["usage"]["cached_input_tokens"] = serde_json::json!(101);
    let mut bad_id = rollout("child", "bad");
    bad_id["payload"]["response_id"] = Value::Null;
    let meta = serde_json::json!({"type":"session_meta","payload":{"id":"child","forked_from_id":"original"}});
    std::fs::write(
        dir.path().join("fork.jsonl"),
        format!(
            "{meta}\n{}\n{wrong}\n{bad_id}\n{}\n{}\n",
            rollout("original", "copied"),
            rollout("child", "resp_1"),
            rollout("child", "resp_2")
        ),
    )
    .unwrap();
    let report = scan_rollouts(&mut store, dir.path(), "acct");
    assert_eq!(
        (report.records_upserted, report.malformed_lines_skipped),
        (2, 2)
    );
    let report = scan_rollouts(&mut store, dir.path(), "acct");
    assert_eq!(
        (report.records_upserted, report.malformed_lines_skipped),
        (0, 0)
    );
    assert_eq!(
        store
            .query_usage_summary(None, None, None, 0, ROLLOUT_NOW)
            .unwrap()
            .total_tokens,
        220
    );
}

#[test]
fn r2955_incremental_scan_never_prices_a_foreign_or_prebinding_context_and_keeps_original_charge() {
    use crate::orchestration::pricing_table::BUILTIN_PRICE_EFFECTIVE_MS;
    use serde_json::json;

    let now = BUILTIN_PRICE_EFFECTIVE_MS + 1000;
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("rollout.jsonl");
    let mut store = OrchestrationStore::open_in_memory("context").unwrap();
    let scan = |db: &mut OrchestrationStore| {
        scan_authorized_directory(
            db,
            dir.path(),
            "acct",
            "codex",
            &AtomicBool::new(false),
            now,
        )
        .unwrap()
    };
    let response = |id: &str, use_model: bool| {
        let mut row = rollout("thread", id);
        row["timestamp"] = json!("2026-12-25T00:00:00.100Z");
        row["payload"]["usage"] = json!({"input_tokens":12,"cached_input_tokens":2,
            "output_tokens":4,"reasoning_output_tokens":3});
        if !use_model {
            row["payload"]["model"] = Value::Null;
        }
        row
    };
    let local = json!({"type":"turn_context","payload":{"turn_id":"turn","model":"gpt-5-codex"}});
    let foreign = json!({"type":"turn_context","payload":{"thread_id":"foreign","turn_id":"turn",
        "model":"claude-opus-4"}});
    let header = json!({"type":"session_meta","payload":{"id":"thread"}});
    std::fs::write(
        &log,
        format!("{header}\n{local}\n{}\n", response("original", true)),
    )
    .unwrap();
    let first = scan(&mut store);
    assert_eq!(
        (first.records_upserted, first.malformed_lines_skipped),
        (1, 0)
    );
    let summary =
        |db: &OrchestrationStore| db.query_usage_summary(None, None, None, 0, now).unwrap();
    let first_summary = summary(&store);
    assert_eq!(first_summary.total_tokens, 16);
    assert_eq!(first_summary.known_estimated_nano_usd, "52750");
    let original = |db: &OrchestrationStore| {
        db.conn
            .query_row(
                "SELECT model,observed_at_ms,estimated_cost_nano,pricing_version,pricing_window_id
            FROM usage_records WHERE account_scope='acct' AND request_id='original'",
                [],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, Option<i64>>(4)?,
                    ))
                },
            )
            .unwrap()
    };
    let saved_original = original(&store);

    // Simulate a pre-binding cursor already containing a model from a foreign
    // turn_context. Preserve the actual reader's offset and prefix/boundary;
    // previously committed usage is not reread, repriced or removed.
    let raw: String = store
        .conn
        .query_row(
            "SELECT last_cumulative_json FROM usage_scan_cursors",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let mut cursor: Value = serde_json::from_str(&raw).unwrap();
    cursor["history"]
        .as_object_mut()
        .unwrap()
        .remove("context_thread");
    cursor["history"]["context"] = json!(["turn", "claude-opus-4"]);
    assert_eq!(
        store
            .conn
            .execute(
                "UPDATE usage_scan_cursors SET last_cumulative_json=?1",
                [cursor.to_string()]
            )
            .unwrap(),
        1
    );
    let append = |rows: &[Value]| {
        let mut file = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        for row in rows {
            writeln!(file, "{row}").unwrap();
        }
    };
    append(&[response("unbound", false)]);
    let stale = scan(&mut store);
    assert_eq!(
        (stale.records_upserted, stale.malformed_lines_skipped),
        (0, 1)
    );
    assert_eq!(summary(&store).known_estimated_nano_usd, "52750");
    assert_eq!(original(&store), saved_original);
    append(&[
        foreign,
        response("wrong-thread", false),
        local,
        response("rebound", false),
    ]);
    let recovered = scan(&mut store);
    assert_eq!(
        (
            recovered.records_upserted,
            recovered.malformed_lines_skipped
        ),
        (1, 2)
    );
    let last = summary(&store);
    assert_eq!(last.total_tokens, 32);
    assert_eq!(last.known_estimated_nano_usd, "105500");
    assert_eq!(original(&store), saved_original);
    let rows: (i64, i64, i64) = store
        .conn
        .query_row(
            "SELECT COUNT(*),SUM(model='gpt-5-codex'),SUM(request_id IN ('unbound','wrong-thread'))
         FROM usage_records",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(rows, (2, 2, 0));
    assert_eq!(scan(&mut store).records_upserted, 0);
}

#[test]
fn r2955_incremental_context_gaps_survive_cursor_commit_and_never_bridge_anonymous_usage() {
    use crate::orchestration::pricing_table::BUILTIN_PRICE_EFFECTIVE_MS;
    use serde_json::json;

    let header = json!({"type":"session_meta","payload":{"id":"thread"}});
    let context = json!({"type":"turn_context","payload":{"turn_id":"turn","model":"gpt-5-codex"}});
    let next = json!({"type":"turn_context","payload":{"thread_id":"thread","turn_id":"next",
        "model":"claude-opus-4"}});
    let mut outer_copy = context.clone();
    outer_copy["copied_from_fork"] = json!(true);
    let mut payload_copy = context.clone();
    payload_copy["payload"]["copied_from_fork"] = json!(true);
    let mut copied_header = header.clone();
    copied_header["copied_from_fork"] = json!(true);
    let missing_turn = json!({"type":"turn_context","payload":{"model":"gpt-5-codex"}});
    let invalid_header = json!({"type":"session_meta","payload":{"id":"invalid/thread"}});
    let event = |total: i64, first: bool| {
        let accumulated = json!({"input_tokens":total,"cached_input_tokens":2,"output_tokens":4});
        let last = if first {
            accumulated.clone()
        } else {
            json!({"input_tokens":1,"output_tokens":0})
        };
        json!({"timestamp":"2026-12-25T00:00:00.100Z","type":"event_msg","payload":{
            "type":"token_count","info":{"total_token_usage":accumulated,"last_token_usage":last}}})
    };
    for (gap, malformed) in [
        (outer_copy, 0),
        (payload_copy, 0),
        (copied_header, 0),
        (missing_turn, 0),
        (invalid_header, 1),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout.jsonl");
        let mut db = OrchestrationStore::open_in_memory("gap").unwrap();
        let now = BUILTIN_PRICE_EFFECTIVE_MS + 1000;
        let scan = |s: &mut OrchestrationStore| {
            scan_authorized_directory(s, dir.path(), "acct", "codex", &AtomicBool::new(false), now)
                .unwrap()
        };
        let append = |rows: &[Value]| {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .unwrap();
            for row in rows {
                writeln!(file, "{row}").unwrap();
            }
        };
        append(&[header.clone(), context.clone(), event(12, true)]);
        assert_eq!(scan(&mut db).records_upserted, 1);
        append(&[gap]);
        let skipped = scan(&mut db);
        assert_eq!(
            (skipped.records_upserted, skipped.malformed_lines_skipped),
            (0, malformed)
        );
        let saved: String = db
            .conn
            .query_row(
                "SELECT last_cumulative_json FROM usage_scan_cursors",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let saved: Value = serde_json::from_str(&saved).unwrap();
        assert_eq!(saved["interrupted"], true);
        assert_eq!(saved["last_input"], 12);
        assert_eq!(saved["line_no"], 4);

        append(&[
            header.clone(),
            next.clone(),
            event(13, false),
            event(14, false),
        ]);
        assert_eq!(scan(&mut db).records_upserted, 2);
        let rows=db.conn.prepare(
            "SELECT usage_quality,turn_id,model,input_tokens,cache_read_tokens,output_tokens,estimated_cost_nano
             FROM usage_records ORDER BY record_key").unwrap()
            .query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,String>(2)?,
                r.get::<_,i64>(3)?,r.get::<_,i64>(4)?,r.get::<_,i64>(5)?,r.get::<_,Option<String>>(6)?)))
                .unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
        let expected = vec![
            (
                "snapshot".to_owned(),
                Some("turn".to_owned()),
                "gpt-5-codex".to_owned(),
                10_i64,
                2_i64,
                4_i64,
                None::<String>,
            ),
            (
                "unallocated".to_owned(),
                None,
                "claude-opus-4".to_owned(),
                0,
                0,
                0,
                None,
            ),
            (
                "snapshot".to_owned(),
                Some("next".to_owned()),
                "claude-opus-4".to_owned(),
                1,
                0,
                0,
                None,
            ),
        ];
        assert_eq!(rows, expected);
        let summary = db.query_usage_summary(None, None, None, 0, now).unwrap();
        assert_eq!(summary.total_tokens, 17);
        assert_eq!(summary.known_estimated_nano_usd, "0");
        assert_eq!(scan(&mut db).records_upserted, 0);
    }
}
