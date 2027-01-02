use super::*;
use crate::orchestration::{
    pricing_authority::tests::responses::TestCatalog,
    usage_ledger::cache_write::Basis,
    usage_scanner::{CodexCumulativeCursor, parse_codex_jsonl_entry},
};

#[test]
fn r2675_matching_gateway_counts_cannot_quote_a_tentative_log_model() {
    let source = TestCatalog::new();
    let mut s = OrchestrationStore::open_in_memory("response-model").unwrap();
    let window = source.publish(&mut s, "model", 100, 1);
    s.conn.execute_batch("INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
        VALUES('r','project','main','test','human','Codex','v1','active',1);
        INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
        VALUES('t','r','one','Codex','a','{}','[]','running',1,1);
        INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,created_at)
        VALUES('d','t',1,'Codex','local','wt','grant','active',1);
        INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
        VALUES('s','d','codex','1','label','thread','wt',1);
        INSERT INTO budget_reservations(scope_key,dispatch_id,turn_id,limit_nano,reserved_nano,state,updated_at_ms)
        VALUES('scope','d','turn','1000','500','reserved',1);").unwrap();
    let raw = json!({"response_id":"resp","session_id":"thread","turn_id":"turn","timestamp_ms":102,
        "usage":{"input_tokens":100,"cached_input_tokens":10,"cache_write_input_tokens":7,
            "output_tokens":11,"reasoning_output_tokens":2}});
    let row = parse_codex_jsonl_entry(
        &raw,
        "label",
        "file",
        1,
        1,
        &mut CodexCumulativeCursor::default(),
        103,
    )
    .unwrap()
    .remove(0);
    s.upsert_measured_usage(&row, Basis::Total, 103).unwrap();
    let mut confirmed = row;
    confirmed.model = "model".into();
    let mut live = confirmed.clone();
    live.source_kind = "realtime_provisional".into();
    live.usage_quality = "provisional".into();
    live.record_key = "rt:codex:label:thread:resp".into();
    live.dispatch_id = Some("d".into());
    s.upsert_measured_usage(&live, Basis::Total, 104).unwrap();

    let key = Key {
        dispatch: "d".into(),
        turn: "turn".into(),
    };
    let measured = [Observed {
        reference: reference("resp".into()).unwrap(),
        input: Some(100),
        output: Some(11),
        cached: Some(10),
        writes: Some(7),
        reasoning: Some(2),
        tier: Some(1),
        lifetimes: Some((3, 4)),
        model: "model".into(),
        sent: 100,
        received: 101,
        pinned: Some(window),
    }];
    let mut view = json!({});
    assert!(project(&s, &key, &measured, &mut view).unwrap().is_none());
    assert_eq!(view["responsesComparison"]["agree"], 1);
    assert!(
        view["responsesComparison"]
            .get("referenceNanoUsd")
            .is_none()
    );

    s.upsert_measured_usage(&confirmed, Basis::Total, 105)
        .unwrap();
    let quote = project(&s, &key, &measured, &mut view).unwrap().unwrap();
    assert_eq!(quote.amounts[&confirmed.record_key], 168);
    assert_eq!(view["responsesComparison"]["referenceNanoUsd"], "168");
}
