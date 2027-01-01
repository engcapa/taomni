use super::*;
use crate::orchestration::{
    usage_ledger::CanonicalUsageInput, usage_scanner::scan_authorized_directory,
};
use std::sync::atomic::AtomicBool;

fn paired(add_links: bool) -> OrchestrationStore {
    let mut s = OrchestrationStore::open_in_memory("usage").unwrap();
    s.conn.execute_batch("INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
        VALUES('r','project','main','test','human','Codex','v1','active',1);
        INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
        VALUES('t-a','r','one','Codex','branch-a','{}','[]','running',1,1),
              ('t-b','r','two','Codex','branch-b','{}','[]','running',1,1);
        INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,created_at)
        VALUES('a','t-a',1,'Codex','local','wt-a','g-a','active',1),
              ('b','t-b',1,'Codex','local','wt-b','g-b','active',1);
        INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
        VALUES('s-a','a','codex','1','same-label','reused','wt-a',1),
              ('s-b','b','codex','1','same-label','reused','wt-b',1);").unwrap();
    if add_links {
        for id in ["a", "b"] {
            s.record_reservation_request_link(
                id,
                "turn-1",
                Some("turn-1"),
                Some(&format!("native-{id}")),
                Some(&format!("request-{id}")),
                5,
            )
            .unwrap();
        }
    }
    s
}

fn input(key: &str, request: &str, turn: &str) -> CanonicalUsageInput {
    CanonicalUsageInput {
        record_key: key.into(),
        source_kind: "codex_jsonl".into(),
        provider_instance: "OpenAI Codex".into(),
        account_scope: "same-label".into(),
        model: "gpt-5-codex".into(),
        session_id: "reused".into(),
        turn_id: Some(turn.into()),
        request_id: Some(request.into()),
        dispatch_id: None,
        category: "primary".into(),
        non_cached_input: 10,
        cache_read: 2,
        cache_write_5m: 1,
        cache_write_1h: 1,
        output: 6,
        reasoning: 4,
        usage_quality: "confirmed".into(),
        reported_cost_nano: Some(2),
        observed_at_ms: 100,
        correction_reason: None,
    }
}

fn owner(s: &OrchestrationStore, key: &str) -> Option<String> {
    s.conn
        .query_row(
            "SELECT dispatch_id FROM usage_records WHERE record_key=?1",
            [key],
            |r| r.get(0),
        )
        .unwrap()
}

fn summary(s: &OrchestrationStore, source: Option<&str>) -> Value {
    serde_json::to_value(
        s.usage_summary_for(&json!({"timezoneName":"UTC","source":source,"generation":s.generation(),"dispatchAttribution":true}), 145)
            .unwrap(),
    )
    .unwrap()
}

#[test]
fn r381_positive_request_and_native_turn_must_agree_even_on_reopen() {
    let mut s = paired(true);
    for (key, req, turn, expected) in [
        ("ok", "request-a", "native-a", Some("a")),
        ("shared-local", "request-b", "turn-1", Some("b")),
        ("conflict", "request-a", "native-b", None),
        ("opposite", "request-b", "native-a", None),
        ("turn-only", "not-linked", "native-b", Some("b")),
        ("ambiguous", "no-hit", "turn-1", None),
    ] {
        let row = input(key, req, turn);
        s.upsert_canonical_usage(&row, 101).unwrap();
        s.upsert_canonical_usage(&row, 102).unwrap();
        assert_eq!(owner(&s, key).as_deref(), expected);
    }
    assert_eq!(
        s.backfill_usage_dispatch_attribution("reused", "a", 103)
            .unwrap(),
        0
    );
    assert_eq!(
        s.backfill_usage_dispatch_attribution("reused", "b", 104)
            .unwrap(),
        0
    );
    s.reconcile_all_settled_dispatch_budgets(105).unwrap();
    for key in ["conflict", "opposite", "ambiguous"] {
        assert!(owner(&s, key).is_none());
    }
    let report = summary(&s, None);
    assert_eq!(
        report["dispatchAttribution"],
        json!({
        "generation":"usage","linkedRecords":3,"linkedTokens":60,"unassignedRecords":3,
        "unassignedTokens":60,"disputedRecords":0,"disputedTokens":0})
    );
    assert_eq!(report["totalTokens"], 120);
    assert_eq!(report["totalReasoning"], 24);
    assert_eq!(report["ambiguousCount"], 0);
    assert_eq!(report["knownReportedNanoUsd"], "12");
    let legacy =
        serde_json::to_value(s.query_usage_summary(None, None, None, 0, 145).unwrap()).unwrap();
    assert!(legacy.get("dispatchAttribution").is_none());
    assert_eq!(legacy["totalTokens"], report["totalTokens"]);
}

#[test]
fn r381_duplicate_request_uses_intersection_and_never_merges_by_default_label() {
    let mut s = paired(true);
    // Legacy links may only have a native turn or request in the pointer table.
    for id in ["a", "b"] {
        s.record_reservation_turn_link(
            id,
            "turn-1",
            Some(&format!("native-{id}")),
            Some("duplicate"),
            105,
        )
        .unwrap();
    }
    let mut row = input("two-hits", "duplicate", "native-b");
    s.upsert_canonical_usage(&row, 106).unwrap();
    assert_eq!(owner(&s, "two-hits").as_deref(), Some("b"));
    row.record_key = "ambiguous".into();
    row.turn_id = Some("turn-1".into());
    s.upsert_canonical_usage(&row, 107).unwrap();
    assert_eq!(owner(&s, "ambiguous"), None);
    row.dispatch_id = Some("a".into());
    row.turn_id = Some("native-b".into());
    assert_eq!(
        s.upsert_canonical_usage(&row, 108).unwrap_err().message_key,
        "orch.error.usageAttributionMismatch"
    );
    assert_eq!(owner(&s, "ambiguous"), None);
    row.record_key = "scoped".into();
    row.dispatch_id = None;
    row.account_scope = "different".into();
    s.upsert_canonical_usage(&row, 109).unwrap();
    assert_eq!(owner(&s, "scoped"), None);
    row.record_key = "other-provider".into();
    row.account_scope = "same-label".into();
    row.provider_instance = "claude-code".into();
    s.upsert_canonical_usage(&row, 110).unwrap();
    assert_eq!(owner(&s, "other-provider"), None);
}

#[test]
fn r2406_late_duplicate_uses_the_same_uniqueness_rule_as_a_fresh_transcript() {
    let mut s = paired(true);
    let row = input("early", "request-a", "turn-1");
    s.upsert_canonical_usage(&row, 101).unwrap();
    s.upsert_canonical_usage(&input("distinct", "request-a", "native-a"), 102)
        .unwrap();
    assert_eq!(summary(&s, None)["dispatchAttribution"]["linkedRecords"], 2);

    // The native turn still selects A. The repeated local turn no longer does.
    s.record_reservation_turn_link("b", "turn-1", Some("native-b"), Some("request-a"), 103)
        .unwrap();
    let mut fresh = row.clone();
    fresh.record_key = "late".into();
    s.upsert_canonical_usage(&fresh, 104).unwrap();
    assert_eq!(owner(&s, "late"), None);
    assert_eq!(
        s.upsert_canonical_usage(&row, 105).unwrap_err().message_key,
        "orch.error.usageReconciliationAmbiguous"
    );
    let mut cross = row;
    cross.dispatch_id = Some("b".into());
    assert_eq!(
        s.upsert_canonical_usage(&cross, 106)
            .unwrap_err()
            .message_key,
        "orch.error.usageAttributionMismatch"
    );
    s.reconcile_all_settled_dispatch_budgets(107).unwrap();
    assert_eq!(owner(&s, "early").as_deref(), Some("a"));
    assert_eq!(owner(&s, "distinct").as_deref(), Some("a"));
    let report = summary(&s, None);
    assert_eq!(
        report["dispatchAttribution"],
        json!({"generation":"usage",
        "linkedRecords":1,"linkedTokens":20,"unassignedRecords":1,"unassignedTokens":20,
        "disputedRecords":1,"disputedTokens":20})
    );
    assert_eq!(report["totalTokens"], 60);
    assert_eq!(report["knownReportedNanoUsd"], "6");
}

#[test]
fn r2407_explicit_realtime_owner_survives_a_tie_but_a_scan_cannot_inherit_it() {
    let mut s = paired(true);
    let mut live = input("live", "request-a", "turn-1");
    live.dispatch_id = Some("a".into());
    live.source_kind = "realtime_provisional".into();
    live.usage_quality = "provisional".into();
    s.upsert_canonical_usage(&live, 101).unwrap();
    s.record_reservation_turn_link("b", "turn-1", Some("native-b"), Some("request-a"), 102)
        .unwrap();
    let scan = input("scan", "request-a", "turn-1");
    assert_eq!(
        s.upsert_canonical_usage(&scan, 103)
            .unwrap_err()
            .message_key,
        "orch.error.usageReconciliationAmbiguous"
    );
    assert_eq!(owner(&s, "live").as_deref(), Some("a"));
    let report = summary(&s, None);
    assert_eq!(report["dispatchAttribution"]["linkedRecords"], 1);
    assert_eq!(report["dispatchAttribution"]["disputedRecords"], 0);
    assert_eq!(report["totalTokens"], 20);
}

#[test]
fn r2408_session_fallback_expires_only_within_the_same_scope_and_can_regain_unique_proof() {
    let mut s = paired(false);
    s.conn
        .execute(
            "UPDATE sessions SET profile_ref='other' WHERE dispatch_id='b'",
            [],
        )
        .unwrap();
    let row = input("session-only", "new-request", "new-turn");
    s.upsert_canonical_usage(&row, 101).unwrap();
    assert_eq!(owner(&s, "session-only").as_deref(), Some("a"));
    assert_eq!(summary(&s, None)["dispatchAttribution"]["linkedRecords"], 1);
    s.conn.execute("INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
        VALUES('s-b-shared','b','codex','1','same-label','reused','wt-b',102)", []).unwrap();
    s.backfill_usage_dispatch_attribution("reused", "b", 102)
        .unwrap();
    assert_eq!(
        summary(&s, None)["dispatchAttribution"]["disputedRecords"],
        1
    );
    assert_eq!(owner(&s, "session-only").as_deref(), Some("a"));
    s.record_reservation_turn_link("a", "turn-1", Some("new-turn"), Some("new-request"), 103)
        .unwrap();
    assert_eq!(summary(&s, None)["dispatchAttribution"]["linkedRecords"], 1);
}

#[test]
fn r381_pending_rows_rebind_only_on_matching_links_and_disputed_provenance_survives_corrections() {
    let mut s = paired(false);
    let disputed = input("late", "request-a", "native-b");
    s.upsert_canonical_usage(&disputed, 100).unwrap();
    assert_eq!(owner(&s, "late"), None);
    s.record_reservation_request_link(
        "a",
        "turn-1",
        Some("turn-1"),
        Some("native-a"),
        Some("request-a"),
        101,
    )
    .unwrap();
    assert_eq!(owner(&s, "late").as_deref(), Some("a"));
    assert_eq!(summary(&s, None)["dispatchAttribution"]["linkedRecords"], 1);
    s.record_reservation_request_link(
        "b",
        "turn-1",
        Some("turn-1"),
        Some("native-b"),
        Some("request-b"),
        102,
    )
    .unwrap();
    assert_eq!(owner(&s, "late").as_deref(), Some("a"));
    let mut correction = input("late", "request-a", "native-a");
    correction.non_cached_input = 0;
    assert!(s.upsert_canonical_usage(&correction, 103).is_err());
    let mut wrong = input("direct", "request-a", "native-b");
    wrong.dispatch_id = Some("b".into());
    assert!(s.upsert_canonical_usage(&wrong, 104).is_err());
    let mut extra = input("extra", "request-b", "native-b");
    extra.source_kind = "acp".into();
    s.upsert_canonical_usage(&extra, 105).unwrap();
    let mut future = input("future", "request-a", "native-b");
    future.observed_at_ms = 146;
    s.upsert_canonical_usage(&future, 146).unwrap();
    let report = summary(&s, Some("codex_jsonl"));
    assert_eq!(
        report["dispatchAttribution"],
        json!({"generation":"usage","linkedRecords":0,"linkedTokens":0,
        "unassignedRecords":0,"unassignedTokens":0,"disputedRecords":1,"disputedTokens":20})
    );
    assert_eq!(report["totalTokens"], 20);
    assert_eq!(summary(&s, None)["totalTokens"], 40);
    let body = report["dispatchAttribution"].to_string();
    for hidden in ["reused", "same-label", "request-a", "native-b", "late"] {
        assert!(!body.contains(hidden));
    }
}

#[test]
fn r381_scanner_conflict_rolls_back_the_batch_and_file_cursor_then_retries_once() {
    let mut s = paired(true);
    let mut live = input("rt", "request-a", "native-a");
    live.source_kind = "realtime_provisional".into();
    live.usage_quality = "provisional".into();
    live.dispatch_id = Some("a".into());
    s.upsert_canonical_usage(&live, 100).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("codex.jsonl");
    let write = |turn: &str| {
        let line = |rid: &str, tid: &str| {
            format!(
                "{}\n",
                json!({"session_id":"reused","response_id":rid,
            "turn_id":tid,"timestamp_ms":101,"usage":{"input_tokens":3,"output_tokens":4}})
            )
        };
        std::fs::write(
            &file,
            line("request-b", "native-b") + &line("request-a", turn),
        )
        .unwrap();
    };
    let scan = |s: &mut OrchestrationStore| {
        scan_authorized_directory(
            s,
            dir.path(),
            "same-label",
            "codex",
            &AtomicBool::new(false),
            103,
        )
    };
    write("native-b");
    assert_eq!(
        scan(&mut s).unwrap_err().message_key,
        "orch.error.usageAttributionMismatch"
    );
    let original:(i64,i64,i64)=s.conn.query_row(
        "SELECT (SELECT count(*) FROM usage_scan_cursors),count(*),sum(input_tokens) FROM usage_records",[],
        |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(original, (0, 1, 10));
    assert_eq!(owner(&s, "rt").as_deref(), Some("a"));
    write("native-a");
    assert_eq!(scan(&mut s).unwrap().records_upserted, 2);
    assert_eq!(scan(&mut s).unwrap().records_upserted, 0);
    assert_eq!(
        owner(&s, "codex:same-label:reused:request-a").as_deref(),
        Some("a")
    );
    assert_eq!(
        owner(&s, "codex:same-label:reused:request-b").as_deref(),
        Some("b")
    );
    let report = summary(&s, None);
    assert_eq!(report["totalTokens"], 14);
    assert_eq!(report["dispatchAttribution"]["linkedRecords"], 2);
}

#[test]
fn r381_ambiguous_transcript_cannot_inherit_a_reused_dispatch() {
    let mut s = paired(true);
    let mut live = input("direct", "duplicate", "turn-1");
    live.source_kind = "realtime_provisional".into();
    live.usage_quality = "provisional".into();
    live.dispatch_id = Some("a".into());
    s.upsert_canonical_usage(&live, 100).unwrap();
    let mut imported = input("no-owner", "duplicate", "turn-1");
    imported.turn_id = None;
    assert_eq!(
        s.upsert_canonical_usage(&imported, 101)
            .unwrap_err()
            .message_key,
        "orch.error.usageReconciliationAmbiguous"
    );
    assert_eq!(owner(&s, "direct").as_deref(), Some("a"));
    assert_eq!(summary(&s, None)["totalTokens"], 20);
}

#[test]
fn r381_signed_final_without_any_usage_rechecks_trust_and_recovers_original_amount() {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("generation-a").unwrap();
    let (id, epoch) = seeded(&mut s, &f, true);
    s.fence_stopped_actor(&id, Some(epoch), &exit(true), 106)
        .unwrap();
    s.import_statement(
        &AuthenticatedPrincipal::desktop_human("main", 110),
        &json!({"statement":f.sign(trust::INVOICE_DOMAIN,&f.invoice(&id))}),
        false,
        110,
    )
    .unwrap();
    s.conn
        .execute(
            "UPDATE dispatches SET state='settled',settled_at=111,slot_held=0 WHERE id=?1",
            [&id],
        )
        .unwrap();
    for (tick, revoked) in [
        (112, false),
        (113, true),
        (114, true),
        (115, false),
        (116, false),
    ] {
        f.pin(revoked);
        s.reconcile_all_settled_dispatch_budgets(tick).unwrap();
        let balance = s.query_budget_status(SCOPE).unwrap();
        assert_eq!(balance.settled_nano, if revoked { "0" } else { "17" });
        if revoked {
            assert!(balance.unknown_nano.parse::<u128>().unwrap() >= 17);
        } else {
            assert_eq!(balance.unknown_nano, "0");
        }
        assert_eq!(summary(&s, None)["dispatchAttribution"]["linkedRecords"], 0);
    }
}

#[test]
fn r381_calendar_projection_requires_the_primary_unlocked_owner_and_original_epoch() {
    let host = OrchestrationService::open_in_memory("g").unwrap();
    let owner = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let request = |params: Value| OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: "calendar".into(),
        command: "usage.summary".into(),
        params,
    };
    let private =
        request(json!({"timezoneName":"UTC","dispatchAttribution":true,"generation":"g"}));
    let legacy = request(json!({"timezoneName":"UTC"}));
    let epoch = host.capture_request_epoch(private.authority_key()).unwrap();
    let report = host.execute(&owner, private.clone());
    assert!(report.ok);
    let body = report.result.unwrap();
    assert_eq!(body["dispatchAttribution"]["generation"], "g");
    assert_eq!(body["dispatchAttribution"]["linkedRecords"], 0);
    assert!(
        !host
            .execute(
                &AuthenticatedPrincipal::desktop_human("detached", now_ms()),
                private.clone()
            )
            .ok
    );
    let mut wrong = owner.clone();
    wrong.audience = "another".into();
    assert!(!host.execute(&wrong, private.clone()).ok);
    for params in [
        json!({"timezoneName":"UTC","generation":"old","dispatchAttribution":true}),
        json!({"timezoneName":"UTC","dispatchAttribution":true}),
        json!({"timezoneName":"UTC","generation":"g","dispatchAttribution":false}),
        json!({"timezoneName":"UTC","generation":"g","dispatchAttribution":"true"}),
        json!({"timezoneOffsetMinutes":0,"generation":"g","dispatchAttribution":true}),
        json!({"timezoneName":"UTC","generation":"g","dispatchAttribution":true,"account":"other"}),
    ] {
        assert!(!host.execute(&owner, request(params)).ok);
    }
    host.on_vault_locked(now_ms()).unwrap();
    assert!(host.capture_request_epoch(private.authority_key()).is_err());
    assert!(!host.execute(&owner, private.clone()).ok);
    let plain = host.execute(&owner, legacy);
    assert!(plain.ok);
    assert!(plain.result.unwrap().get("dispatchAttribution").is_none());
    host.on_vault_unlocked();
    assert!(
        !host
            .execute_at_epoch(&owner, private.clone(), Ok(None), epoch)
            .ok
    );
    assert!(host.execute(&owner, private).ok);
}

#[test]
fn r381_verified_account_never_uses_label_only_as_dispatch_proof() {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("generation-a").unwrap();
    let (id, _) = seeded(&mut s, &f, true);
    let mut raw = input("unverified", "unrelated", "unrelated");
    raw.provider_instance = "claude-code".into();
    raw.account_scope = "verified-a".into();
    raw.source_kind = "claude_jsonl".into();
    raw.session_id = "session".into();
    raw.turn_id = None;
    s.upsert_canonical_usage(&raw, 106).unwrap();
    assert!(owner(&s, "unverified").is_none());
    assert_eq!(
        s.backfill_usage_dispatch_attribution("session", &id, 107)
            .unwrap(),
        0
    );
    s.reconcile_all_settled_dispatch_budgets(108).unwrap();
    assert!(owner(&s, "unverified").is_none());
    s.record_reservation_request_link(&id, "turn-1", None, Some("native"), Some("unrelated"), 109)
        .unwrap();
    assert_eq!(owner(&s, "unverified"), Some(id));
}

#[test]
fn r381_pending_reconciliation_advances_across_unresolved_pages_and_only_targets_its_session() {
    let mut s = paired(false);
    s.conn.execute_batch(
        "WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n<260)
         INSERT INTO usage_records(record_key,source_kind,provider_instance,account_scope,model,session_id,
           request_id,usage_quality,price_quality,input_tokens,observed_at_ms,updated_at_ms)
         SELECT 'row-'||n,'codex_jsonl','codex','same-label','model','reused',
           CASE WHEN n IN (1,128,129,256,257,260) THEN 'request-a' ELSE 'none' END,
           'confirmed','unknown',1,100,100 FROM seq;"
    ).unwrap();
    s.record_reservation_request_link(
        "a",
        "turn-1",
        None,
        Some("native-a"),
        Some("request-a"),
        101,
    )
    .unwrap();
    let report = summary(&s, None);
    assert_eq!(report["dispatchAttribution"]["linkedRecords"], 6);
    assert_eq!(report["dispatchAttribution"]["unassignedRecords"], 254);
    assert_eq!(report["totalTokens"], 260);
    s.reconcile_all_settled_dispatch_budgets(102).unwrap();
    assert_eq!(summary(&s, None), report);
}

#[path = "usage_counter_ledger_tests.rs"]
mod counters;
