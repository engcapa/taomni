//! The scanner and ledger use the real in-memory schema, signed fixture
//! catalogs and a synthetic confirmed effect. No account provider is used.
//! The dispatch remains active, so recording the price cannot settle it.
use super::{Basis, CanonicalUsageInput, OrchestrationStore};
use crate::orchestration::{
    pricing_authority::tests::responses::TestCatalog,
    usage_scanner::{CodexCumulativeCursor, parse_codex_jsonl_entry},
};
use rusqlite::params;
use serde_json::json;
use sha2::{Digest, Sha256};

fn log(at: Option<i64>, now: i64) -> CanonicalUsageInput {
    let mut value = json!({"thread_id":"session","turn_id":"native","response_id":"resp",
        "model":"model","input_tokens":100,"cached_input_tokens":10,"cache_write_input_tokens":7,
        "output_tokens":11,"reasoning_output_tokens":4,"total_tokens":111});
    if let Some(at) = at {
        value["timestamp_ms"] = json!(at);
    }
    parse_codex_jsonl_entry(
        &value,
        "acct",
        "file",
        1,
        1,
        &mut CodexCumulativeCursor::default(),
        now,
    )
    .unwrap()
    .pop()
    .unwrap()
}

fn fixture(catalog: &TestCatalog, pinned: bool) -> (OrchestrationStore, i64) {
    let mut store = OrchestrationStore::open_in_memory("g").unwrap();
    let first = catalog.publish(&mut store, "model", 100, 1);
    store.conn.execute_batch(r#"
        INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
        VALUES('r','project','main','test','human','Codex','v1','active',1);
        INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
        VALUES('t','r','one','Codex','branch','{}','[]','running',1,1);
        INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,created_at)
        VALUES('a','t',1,'Codex','local','wt','g','active',1);
        INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
        VALUES('s','a','codex','1','acct','session','wt',1);
        INSERT INTO dispatch_billing_pins(dispatch_id,epoch,profile_generation,identity_json,verified_at_ms)
        VALUES('a',1,'g','{"provider":"codex"}',1);
        INSERT INTO billing_identities(dispatch_id,profile_generation,native_session_ref,identity_json,verified_at_ms)
        VALUES('a','g','session','{"provider":"codex"}',1);
        INSERT INTO budget_reservations(scope_key,dispatch_id,turn_id,limit_nano,reserved_nano,state,updated_at_ms)
        VALUES('scope','a','turn-1','9000','7000','reserved',1);
        INSERT INTO reservation_request_links(dispatch_id,reservation_turn_id,local_turn_id,native_turn_id,provider_request_id,created_at_ms)
        VALUES('a','turn-1','local','native','',2);
        INSERT INTO effects(operation_id,run_id,task_id,dispatch_id,request_id,kind,target_ref,state,created_at,updated_at)
        VALUES('op','r','t','a','request','model.request','model','confirmed',110,120);
    "#).unwrap();
    let reference = hex::encode(Sha256::digest(
        json!(["taomni.model.usage.v1", "codex", "resp"]).to_string(),
    ));
    store.conn.execute(
        "INSERT INTO model_response_usage(operation_id,dispatch_id,epoch,profile_generation,provider,response_ref,
            input_tokens,cache_read,codex_writes,codex_writes_30m,codex_writes_12h,output_tokens,reasoning,
            codex_service_tier,codex_pricing_window_id)
         VALUES('op','a',1,'g','codex',?1,100,10,7,3,4,11,4,2,?2)",
        params![reference, pinned.then_some(first)],
    ).unwrap();
    (store, first)
}

fn imported(store: &mut OrchestrationStore, log: &CanonicalUsageInput, now: i64) -> i64 {
    store.upsert_measured_usage(log, Basis::Total, now).unwrap();
    store.conn.query_row(
        "SELECT pricing_window_id FROM usage_records WHERE record_key=?1 AND price_quality='missing_price'
           AND estimated_cost_nano IS NULL AND reported_cost_nano IS NULL",
        [&log.record_key], |row|row.get(0),
    ).unwrap()
}

#[test]
fn r2856_first_delayed_log_uses_its_confirmed_original_window_without_replacing_the_current_one() {
    let catalog = TestCatalog::new();
    let (mut store, first) = fixture(&catalog, true);
    let latest = catalog.publish_changed(&mut store, "model", 200, 2, 13);
    assert_ne!(first, latest);
    let record = log(Some(120), 250);
    assert!(record.dispatch_id.is_none());
    assert_eq!(imported(&mut store, &record, 250), first);
    assert_eq!(store.latest_pricing_snapshot().window_id, Some(latest));
    let third = catalog.refresh(&mut store, "signed:fixture:2", 260);
    assert_eq!(imported(&mut store, &log(Some(270), 270), 270), first);
    assert_eq!(store.latest_pricing_snapshot().window_id, Some(third));
    assert!(store.conn.query_row(
        "SELECT count(*)=1 AND min(u.observed_at_ms)=120 AND min(u.pricing_version)='signed:fixture:1'
           AND min(b.state)='reserved' AND min(b.reserved_nano)='7000' AND min(b.settled_nano) IS NULL
         FROM usage_records u JOIN budget_reservations b ON b.dispatch_id=u.dispatch_id",
        [], |r|r.get::<_,bool>(0),
    ).unwrap());
}

#[test]
fn r2857_same_edition_refresh_keeps_the_exact_original_id_and_rejects_an_expired_observation() {
    let catalog = TestCatalog::new();
    let (mut store, original) = fixture(&catalog, true);
    let later = catalog.refresh(&mut store, "signed:fixture:1", 200);
    assert_ne!(original, later);
    assert_eq!(imported(&mut store, &log(Some(199), 230), 230), original);
    for (at, valid) in [(600_099, true), (600_100, false)] {
        let (mut store, first) = fixture(&catalog, true);
        let latest = catalog.publish_changed(&mut store, "model", 600_200, 2, 13);
        assert_eq!(
            imported(&mut store, &log(Some(at), 600_250), 600_250),
            if valid { first } else { latest }
        );
    }
}

#[test]
fn r2858_no_backfill_from_missing_confirmation_late_clock_or_an_unverified_receipt() {
    for case in [
        "unconfirmed",
        "unpriced",
        "unknown-alias",
        "missing-time",
        "too-early",
        "at-switch",
        "revoked",
        "other-model",
        "different-usage",
        "unrelated-response",
        "other-turn",
        "disputed-turn",
    ] {
        let catalog = TestCatalog::new();
        let (mut store, _) = fixture(&catalog, case != "unpriced");
        let latest = catalog.publish_changed(&mut store, "model", 200, 2, 13);
        let mut record = log(Some(145), 300);
        match case {
            "unconfirmed" => {
                store
                    .conn
                    .execute("UPDATE effects SET state='unknown'", [])
                    .unwrap();
            }
            "unpriced" => {}
            "unknown-alias" => {
                store
                    .conn
                    .execute(
                        "UPDATE reservation_request_links SET provider_request_id='resp'",
                        [],
                    )
                    .unwrap();
                record.turn_id = Some("unknown-alias".into());
            }
            "missing-time" => record = log(None, 300),
            "too-early" => record = log(Some(119), 300),
            "at-switch" => record = log(Some(200), 300),
            "revoked" => catalog.revoke(),
            "other-model" => record.model = "model-other".into(),
            "different-usage" => record.reasoning = 3,
            "unrelated-response" => record.request_id = Some("other".into()),
            "other-turn" => {
                store
                    .conn
                    .execute(
                        "UPDATE reservation_request_links SET reservation_turn_id='resume-2'",
                        [],
                    )
                    .unwrap();
            }
            "disputed-turn" => {
                store.conn.execute(
                "INSERT INTO reservation_request_links(dispatch_id,reservation_turn_id,provider_request_id,created_at_ms)
                 VALUES('a','resume-2','resp',122)", []).unwrap();
            }
            _ => unreachable!(),
        }
        assert_eq!(imported(&mut store, &record, 300), latest, "{case}");
    }
}

#[test]
fn r2859_the_same_request_on_another_dispatch_and_an_already_recorded_window_are_not_reassigned() {
    let catalog = TestCatalog::new();
    let (mut store, _) = fixture(&catalog, true);
    let latest = catalog.publish_changed(&mut store, "model", 200, 2, 13);
    store.conn.execute_batch("
        INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
        VALUES('peer','r','two','Codex','second','{}','[]','running',1,1);
        INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,created_at)
        VALUES('b','peer',1,'Codex','local','wt2','g','active',1);
        INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
        VALUES('other','b','codex','1','other','session','wt2',1);
        INSERT INTO reservation_request_links(dispatch_id,reservation_turn_id,native_turn_id,provider_request_id,created_at_ms)
        VALUES('b','turn-1','native','resp',3);").unwrap();
    let mut other = log(Some(125), 250);
    other.account_scope = "other".into();
    other.record_key = "codex:other:session:resp".into();
    assert_eq!(imported(&mut store, &other, 250), latest);
    let owner: String = store
        .conn
        .query_row("SELECT dispatch_id FROM usage_records", [], |r| r.get(0))
        .unwrap();
    assert_eq!(owner, "b");
    assert_eq!(imported(&mut store, &log(Some(202), 250), 250), latest);
    assert_eq!(imported(&mut store, &log(Some(125), 260), 260), latest);
    assert_eq!(
        store
            .conn
            .query_row(
                "SELECT observed_at_ms FROM usage_records WHERE dispatch_id='a'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        202
    );
}

#[test]
fn r2857_delayed_logs_need_the_exact_issuer_handover_and_a_still_verifiable_previous_signature() {
    for (last, revoked, valid) in [(1, false, true), (2, false, false), (1, true, false)] {
        let catalog = TestCatalog::new();
        let (mut store, original) = fixture(&catalog, true);
        let mut policy = catalog.transfer(200, last, 1);
        let current = catalog.successor_price(&mut store, "model", 200, 1, 13);
        if revoked {
            policy["previous"]["revoked"] = json!(true);
            catalog.apply_schedule(&policy);
        }
        assert!(store.latest_pricing_snapshot().is_verified());
        assert_eq!(
            imported(&mut store, &log(Some(130), 250), 250),
            if valid { original } else { current }
        );
    }
}

#[test]
fn r2886_first_import_after_repeated_or_changed_prices_keeps_the_confirmed_window() {
    for mode in ["same", "skipped", "different"] {
        let catalog = TestCatalog::new();
        let (mut store, first) = fixture(&catalog, true);
        let current = match mode {
            "same" => {
                catalog.refresh(&mut store, "signed:fixture:1", 200);
                catalog.refresh(&mut store, "signed:fixture:1", 275)
            }
            // Formerly refused solely because the original was not adjacent.
            "skipped" => {
                catalog.publish_changed(&mut store, "model", 200, 2, 13);
                catalog.refresh(&mut store, "signed:fixture:2", 275)
            }
            _ => {
                catalog.publish_changed(&mut store, "model", 200, 2, 13);
                catalog.publish_changed(&mut store, "model", 275, 3, 19)
            }
        };
        assert_eq!(current, first + 2);
        let record = log(Some(145), 300);
        assert_eq!(imported(&mut store, &record, 300), first, "{mode}");
        assert_eq!(imported(&mut store, &log(Some(289), 320), 320), first);
        assert_eq!(store.latest_pricing_snapshot().window_id, Some(current));
        assert!(store.conn.query_row(
            "SELECT count(*)=1 AND min(u.observed_at_ms)=145 AND min(u.pricing_version)='signed:fixture:1'
               AND min(b.state)='reserved' AND min(b.reserved_nano)='7000' AND min(b.settled_nano) IS NULL
             FROM usage_records u JOIN budget_reservations b ON b.dispatch_id=u.dispatch_id",
            [], |r|r.get::<_,bool>(0),
        ).unwrap());
    }
}

#[test]
fn r2887_confirmation_and_observation_must_both_precede_the_first_refresh() {
    for (confirmed, observed, valid) in [
        (199, 199, true),
        (120, 200, false),
        (120, 225, false),
        (200, 200, false),
        (201, 199, false),
    ] {
        let catalog = TestCatalog::new();
        let (mut store, first) = fixture(&catalog, true);
        store
            .conn
            .execute("UPDATE effects SET updated_at=?1", [confirmed])
            .unwrap();
        catalog.refresh(&mut store, "signed:fixture:1", 200);
        let latest = catalog.publish_changed(&mut store, "model", 275, 2, 13);
        assert_eq!(
            imported(&mut store, &log(Some(observed), 300), 300),
            if valid { first } else { latest },
            "{confirmed}/{observed}"
        );
    }
}

#[test]
fn r2888_intact_endpoints_cannot_hide_a_missing_invalid_or_reordered_middle() {
    for damage in [
        "DELETE FROM usage_pricing_windows WHERE id=?1",
        "UPDATE usage_pricing_windows SET stale_after_ms=fetched_at_ms WHERE id=?1",
        "UPDATE usage_pricing_windows SET fetched_at_ms=300 WHERE id=?1",
        "UPDATE usage_pricing_windows SET fetched_at_ms=301 WHERE id=?1",
        // Sequence 1 is still signed and valid at 250, but follows sequence 2.
        "UPDATE usage_pricing_windows SET pricing_version='signed:fixture:1' WHERE id=?1",
        "DELETE FROM signed_price_receipts WHERE pricing_version=(SELECT pricing_version FROM usage_pricing_windows WHERE id=?1)",
        "UPDATE signed_price_receipts SET envelope='{}' WHERE pricing_version=(SELECT pricing_version FROM usage_pricing_windows WHERE id=?1)",
    ] {
        let catalog = TestCatalog::new();
        let (mut store, first) = fixture(&catalog, true);
        catalog.publish_changed(&mut store, "model", 200, 2, 13);
        let middle = catalog.publish_changed(&mut store, "model", 250, 3, 14);
        let latest = catalog.publish_changed(&mut store, "model", 300, 4, 15);
        // Simulate a damaged history in this fixture's private in-memory database.
        store
            .conn
            .execute_batch(
                "DROP TRIGGER usage_pricing_window_no_update;
             DROP TRIGGER usage_pricing_window_no_delete;
             DROP TRIGGER immutable_signed_price_receipts;
             DROP TRIGGER retain_signed_price_receipts;",
            )
            .unwrap();
        assert_eq!(store.conn.execute(damage, [middle]).unwrap(), 1);
        assert!(
            store
                .pricing_snapshot_for_observation("signed:fixture:1", Some(first))
                .unwrap()
                .is_verified()
        );
        assert!(store.latest_pricing_snapshot().is_verified());
        assert_eq!(
            imported(&mut store, &log(Some(145), 350), 350),
            latest,
            "{damage}"
        );
    }
}

#[test]
fn r2889_each_intermediate_issuer_requires_its_own_exact_handover() {
    for case in ["valid", "revoked", "wrong-last", "wrong-first"] {
        let catalog = TestCatalog::new();
        let (mut store, first) = fixture(&catalog, true);
        let mut schedule = catalog.schedule();
        catalog.publish(&mut store, "model", 175, 18);
        catalog.successor_price(&mut store, "model", 200, 1, 2);
        catalog
            .scheduled_price(&mut store, "third", 250, 7, 3)
            .unwrap();
        let latest = catalog
            .scheduled_price(&mut store, "fourth", 300, 5, 4)
            .unwrap();
        match case {
            "valid" => {}
            "revoked" => schedule["issuers"][1]["revoked"] = json!(true),
            "wrong-last" => schedule["changes"][1]["previousLastSequence"] = json!(2),
            _ => schedule["changes"][1]["nextFirstSequence"] = json!(6),
        }
        catalog.apply_schedule(&schedule);
        assert!(store.latest_pricing_snapshot().is_verified());
        assert_eq!(
            imported(&mut store, &log(Some(174), 350), 350),
            if case == "valid" { first } else { latest },
            "{case}"
        );
    }
}

#[test]
fn r2890_limits_include_both_endpoints_and_count_repeated_envelopes_each_time() {
    for (windows, editions, padded, valid) in [
        (64, 3, false, true),
        (65, 3, false, false),
        (33, 32, false, true),
        (33, 33, false, false),
        (32, 3, true, true),
        (33, 3, true, false),
    ] {
        let catalog = TestCatalog::new();
        let (mut store, first) = fixture(&catalog, true);
        for seq in 2..editions {
            if padded {
                assert_eq!(seq, 2);
                catalog.publish_padded(&mut store, 200);
            } else {
                catalog.publish_changed(&mut store, "model", 198 + i64::from(seq), seq, 13);
            }
        }
        let repeated = format!("signed:fixture:{}", editions - 1);
        for offset in 0..windows - editions {
            catalog.refresh(&mut store, &repeated, 250 + i64::from(offset));
        }
        let latest = catalog.publish_changed(&mut store, "model", 350, editions, 19);
        assert_eq!(latest - first + 1, i64::from(windows));
        assert_eq!(
            imported(&mut store, &log(Some(145), 400), 400),
            if valid { first } else { latest },
            "{windows}/{editions}/{padded}"
        );
    }
}
