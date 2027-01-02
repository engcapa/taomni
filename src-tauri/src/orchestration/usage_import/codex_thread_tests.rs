//! In-memory Codex import and cursor rollback. No user files or providers.
use super::*;
use crate::orchestration::{
    pricing_table::BUILTIN_PRICE_EFFECTIVE_MS, usage_ledger::cache_write::Basis,
    usage_scanner::parse_codex_jsonl_entry,
};
use serde_json::json;

const NOW: i64 = BUILTIN_PRICE_EFFECTIVE_MS + 100;
const FILE: &str = "fixture";

fn flat(process: &str) -> Value {
    json!({"thread_id":"thread","session_id":process,"turn_id":"turn","response_id":"response",
        "timestamp_ms":NOW,"model":"gpt-5-codex","usage":{"input_tokens":12,
        "cached_input_tokens":2,"output_tokens":4,"reasoning_output_tokens":3}})
}

fn rollout(process: &str) -> Value {
    json!({"type":"token_usage_record","timestamp":"2026-12-25T00:00:00.100Z","payload":flat(process)})
}

fn legacy(process: &str) -> Value {
    let mut row = flat(process);
    row.as_object_mut().unwrap().remove("thread_id");
    row
}

fn parse(row: &Value, state: &mut CodexCumulativeCursor) -> Option<Vec<CanonicalUsageInput>> {
    parse_codex_jsonl_entry(row, "acct", FILE, 1, state.line_no, state, NOW)
}

fn commit(s: &mut OrchestrationStore, lines: &[Value]) -> Result<()> {
    let expected = Cursor::load(s, "acct", FILE)?;
    let mut state: CodexCumulativeCursor = expected
        .as_ref()
        .and_then(|prior| prior.cumulative.as_deref())
        .map(|raw| serde_json::from_str(raw).unwrap())
        .unwrap_or_default();
    let mut inputs = Vec::new();
    let mut previous_keys = Vec::new();
    for row in lines {
        state.line_no += 1;
        for input in parse(row, &mut state).unwrap() {
            if let Some(previous) = previous_key(row, &input, FILE) {
                previous_keys.push((inputs.len(), previous));
            }
            inputs.push((input, Basis::Total.into()));
        }
    }
    let next = Cursor {
        generation: 1,
        offset: state.line_no as i64,
        prefix: "test".into(),
        cumulative: Some(serde_json::to_string(&state).unwrap()),
        updated: NOW + state.line_no as i64,
    };
    Batch {
        scope: "acct",
        file: FILE,
        expected: expected.as_ref(),
        next: &next,
        first_total: None,
        inputs: &inputs,
        previous_keys: &previous_keys,
        bytes: lines.len() as u64,
    }
    .commit(s)
}

fn assert_once(s: &OrchestrationStore, session: &str) {
    let (id, quality, source, count): (String, String, String, i64) = s
        .conn
        .query_row(
            "SELECT session_id,usage_quality,source_kind,COUNT(*) OVER () FROM usage_records",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        (id, quality, source, count),
        (session.into(), "confirmed".into(), "codex_jsonl".into(), 1)
    );
    let summary = s
        .query_usage_summary(None, None, None, 0, NOW + 100)
        .unwrap();
    assert_eq!(summary.total_tokens, 16);
    assert_eq!(summary.known_estimated_nano_usd, "52750");
}

#[test]
fn r2806_flat_recordings_and_rollouts_share_one_charge_across_processes_and_pages() {
    for pair in [
        [rollout("process-a"), flat("process-b")],
        [flat("process-b"), rollout("process-a")],
    ] {
        let mut store = OrchestrationStore::open_in_memory("threads").unwrap();
        commit(&mut store, &pair[..1]).unwrap();
        commit(&mut store, &pair[1..]).unwrap();
        commit(&mut store, &[flat("process-c"), flat("process-a")]).unwrap();
        assert_once(&store, "thread");
        let cursor = Cursor::load(&store, "acct", FILE).unwrap().unwrap();
        assert_eq!(cursor.offset, 4);
        assert!(!cursor.cumulative.unwrap().contains("process-"));
    }
}

#[test]
fn r2807_late_formal_count_keeps_one_native_thread_and_original_observation() {
    for live_first in [true, false] {
        let mut s = OrchestrationStore::open_in_memory("live-thread").unwrap();
        let mut live = parse(&rollout("old"), &mut Default::default())
            .unwrap()
            .pop()
            .unwrap();
        live.source_kind = "realtime_provisional".into();
        live.record_key = "rt:codex:acct:thread:response".into();
        live.usage_quality = "provisional".into();
        live.observed_at_ms = NOW - 1;
        live.output = 20;
        if live_first {
            s.upsert_measured_usage(&live, Basis::Total, NOW).unwrap();
        }
        commit(&mut s, &[flat("process")]).unwrap();
        if !live_first {
            s.upsert_measured_usage(&live, Basis::Total, NOW + 3)
                .unwrap();
        }
        assert_once(&s, "thread");
        let observed: i64 = s
            .conn
            .query_row("SELECT observed_at_ms FROM usage_records", [], |r| r.get(0))
            .unwrap();
        assert_eq!(observed, if live_first { NOW - 1 } else { NOW });
    }
}

#[test]
fn r2807_invalid_explicit_thread_never_falls_back_to_process_or_file() {
    for invalid in [
        Value::Null,
        json!(9),
        json!(""),
        json!("an/id"),
        json!("x".repeat(257)),
    ] {
        let mut row = flat("legacy");
        row["thread_id"] = invalid;
        assert!(parse(&row, &mut Default::default()).is_none());
    }
    for (v, expected) in [
        (legacy("legacy:name"), "legacy:name"),
        (legacy("older"), "older"),
    ] {
        let row = parse(&v, &mut Default::default()).unwrap().pop().unwrap();
        assert_eq!(row.session_id, expected);
        assert_eq!(previous_key(&v, &row, FILE), None);
    }
    let mut v = legacy("old");
    v.as_object_mut().unwrap().remove("session_id");
    assert_eq!(
        parse(&v, &mut Default::default()).unwrap()[0].session_id,
        FILE
    );
}

#[test]
fn r2808_old_process_key_blocks_duplicate_and_cursor_advance_in_both_orders() {
    for incoming in [flat("process"), rollout("process")] {
        let mut s = OrchestrationStore::open_in_memory("old-key").unwrap();
        commit(&mut s, &[legacy("process")]).unwrap();
        let before = Cursor::load(&s, "acct", FILE).unwrap();
        let mut unrelated = flat("another");
        unrelated["response_id"] = json!("other");
        for _ in 0..2 {
            let err = commit(&mut s, &[unrelated.clone(), incoming.clone()]).unwrap_err();
            assert_eq!(err.message_key, "orch.error.usageReconciliationAmbiguous");
            assert_eq!(Cursor::load(&s, "acct", FILE).unwrap(), before);
            assert_once(&s, "process");
        }
        for pair in [
            [incoming.clone(), legacy("process")],
            [legacy("process"), incoming.clone()],
        ] {
            let mut empty = OrchestrationStore::open_in_memory("same-batch").unwrap();
            assert!(commit(&mut empty, &pair).is_err());
            assert_eq!(Cursor::load(&empty, "acct", FILE).unwrap(), None);
            assert_eq!(
                empty
                    .conn
                    .query_row("SELECT COUNT(*) FROM usage_records", [], |r| r
                        .get::<_, i64>(0))
                    .unwrap(),
                0
            );
        }
    }
}

fn two_threads() -> OrchestrationStore {
    let s = OrchestrationStore::open_in_memory("two-threads").unwrap();
    s.conn.execute_batch(
        "INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
         VALUES('r','project','main','test','desktop-human','Codex','1','active',1);").unwrap();
    for name in ["process", "thread"] {
        s.conn.execute("INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
           VALUES(?1,'r','read','Codex',?1,'{}','[]','running',1,1)",[name]).unwrap();
        s.conn.execute("INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,created_at)
           VALUES(?1,?1,1,'Codex','local',?1,'g','active',1)",[name]).unwrap();
        s.conn.execute("INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
           VALUES('sess-'||?1,?1,'codex','1','acct',?1,'worktree',1)",[name]).unwrap();
        s.conn.execute("INSERT INTO reservation_request_links(dispatch_id,reservation_turn_id,local_turn_id,native_turn_id,provider_request_id,created_at_ms)
           VALUES(?1,'turn-1','local','turn','response',1)",[name]).unwrap();
    }
    s
}

#[test]
fn r2809_separate_original_dispatches_can_prove_independent_homonymous_responses() {
    let mut s = two_threads();
    commit(&mut s, &[legacy("process")]).unwrap();
    commit(&mut s, &[flat("process")]).unwrap();
    commit(&mut s, &[flat("process")]).unwrap();
    let separate: i64 = s
        .conn
        .query_row(
            "SELECT COUNT(DISTINCT dispatch_id) FROM usage_records WHERE dispatch_id=session_id",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(separate, 2);
    assert_eq!(
        s.query_usage_summary(None, None, None, 0, NOW + 100)
            .unwrap()
            .total_tokens,
        32
    );
    for change in [
        "DELETE FROM reservation_request_links WHERE dispatch_id='process'",
        "INSERT INTO reservation_request_links(dispatch_id,reservation_turn_id,local_turn_id,native_turn_id,provider_request_id,created_at_ms)
            VALUES('thread','resume-2','local','turn','response',2)",
        "UPDATE reservation_request_links SET native_turn_id='other' WHERE dispatch_id='process'",
    ] {
        let mut s = two_threads();
        s.conn.execute(change, []).unwrap();
        commit(&mut s, &[legacy("process")]).unwrap();
        assert!(commit(&mut s, &[flat("process")]).is_err(), "{change}");
        assert_once(&s, "process");
    }
}

fn total(thread: Value, process: &str, count: u64) -> Value {
    json!({"type":"token_count","thread_id":thread,"session_id":process,
       "info":{"total_token_usage":{"input_tokens":count,"output_tokens":2}}})
}

#[test]
fn r2810_same_thread_counts_deltas_after_process_swap_and_rebaselines_after_damage() {
    let mut s = OrchestrationStore::open_in_memory("counter").unwrap();
    commit(&mut s, &[total(json!("thread"), "p1", 10)]).unwrap();
    commit(
        &mut s,
        &[
            total(json!("thread"), "p2", 14),
            total(json!("thread"), "p3", 14),
        ],
    )
    .unwrap();
    let summary = s
        .query_usage_summary(None, None, None, 0, NOW + 100)
        .unwrap();
    assert_eq!(summary.total_tokens, 16);
    assert_eq!(summary.codex_baselines, 0);
    let state = Cursor::load(&s, "acct", FILE)
        .unwrap()
        .unwrap()
        .cumulative
        .unwrap();
    let mut cur: CodexCumulativeCursor = serde_json::from_str(&state).unwrap();
    assert!(parse(&total(Value::Null, "p2", 16), &mut cur).is_none());
    let next = parse(&total(json!("thread"), "p2", 22), &mut cur).unwrap();
    assert_eq!(next[0].usage_quality, "unallocated");
    assert_eq!(
        parse(&total(json!("thread"), "p3", 25), &mut cur).unwrap()[0].non_cached_input,
        3
    );
    let other = parse(&total(json!("other"), "p3", 30), &mut cur).unwrap();
    assert_eq!(other[0].usage_quality, "unallocated");
}

#[test]
fn r2808_scanner_replays_only_the_uncommitted_page_until_the_old_key_is_resolved() {
    use crate::orchestration::usage_scanner::scan_authorized_directory;
    use std::sync::atomic::AtomicBool;
    let mut store = OrchestrationStore::open_in_memory("pages").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("fixture.jsonl");
    let first = format!("{}{}\n", "{}\n".repeat(63), legacy("process"));
    let mut separate = flat("new");
    separate["response_id"] = json!("second");
    // The process-only response was committed on the first page. A later
    // thread-bearing copy is ambiguous until independently corroborated.
    std::fs::write(&file, format!("{first}{separate}\n{}\n", flat("process"))).unwrap();
    for _ in 0..2 {
        let err = scan_authorized_directory(
            &mut store,
            dir.path(),
            "acct",
            "auto",
            &AtomicBool::new(false),
            NOW + 1,
        )
        .unwrap_err();
        assert_eq!(err.message_key, "orch.error.usageReconciliationAmbiguous");
        assert_once(&store, "process");
        let cursor: i64 = store
            .conn
            .query_row("SELECT byte_offset FROM usage_scan_cursors", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(cursor, first.len() as i64);
    }
    // The corrected input preserves the committed prefix. An unrelated
    // thread and the original response now contribute one record each.
    std::fs::write(&file, format!("{first}{separate}\n")).unwrap();
    for expected in [1, 0] {
        let report = scan_authorized_directory(
            &mut store,
            dir.path(),
            "acct",
            "codex",
            &AtomicBool::new(false),
            NOW + 2,
        )
        .unwrap();
        assert_eq!(report.records_upserted, expected);
        assert_eq!(
            store
                .query_usage_summary(None, None, None, 0, NOW + 100)
                .unwrap()
                .total_tokens,
            32
        );
    }
}
