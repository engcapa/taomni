//! No provider call or worker launch. Drive the actual measured usage,
//! exit, late import and budget reconciliation paths in an isolated store.
use super::*;
use crate::orchestration::{
    contract::{WorkerDoneParams, WorkerOutcome},
    usage_ledger::{CanonicalUsageInput, cache_write::Basis},
};

fn install(f: &Fixture, catalog: &TestCatalog) {
    f.owner
        .commit(|s| {
            catalog.publish(s, &f.state.manifest.model, now_ms() - 60_000, 1);
            Ok(())
        })
        .unwrap()
}

fn ingest(f: &Fixture, request: &str, report: Option<u128>) {
    let at = now_ms();
    let record = CanonicalUsageInput {
        record_key: format!("gateway-request-{request}"),
        source_kind: "codex_jsonl".into(),
        provider_instance: "codex".into(),
        account_scope: "review".into(),
        model: f.state.manifest.model.clone(),
        session_id: "thread-a".into(),
        turn_id: Some("native-a".into()),
        request_id: Some(request.into()),
        dispatch_id: Some(f.state.dispatch.clone()),
        category: "primary".into(),
        non_cached_input: 83,
        cache_read: 10,
        cache_write_5m: 7,
        cache_write_1h: 0,
        output: 11,
        reasoning: 4,
        usage_quality: "confirmed".into(),
        reported_cost_nano: report,
        observed_at_ms: at,
        correction_reason: None,
    };
    f.owner
        .commit(|s| s.upsert_measured_usage(&record, Basis::Total, at))
        .unwrap();
}

fn stop(f: &Fixture) {
    f.owner
        .commit(|s| {
            let revision: i64 = s
                .conn
                .query_row(
                    "SELECT revision FROM tasks WHERE id=?1",
                    [&f.state.task],
                    |r| r.get(0),
                )
                .unwrap();
            s.worker_done(
                &WorkerDoneParams {
                    task_id: f.state.task.clone(),
                    dispatch_id: f.state.dispatch.clone(),
                    revision: revision.to_string(),
                    outcome: WorkerOutcome::Succeeded,
                    evidence_refs: vec!["proof:1".into()],
                },
                now_ms(),
            )?;
            s.confirm_stop(&f.state.dispatch, now_ms())?;
            Ok(())
        })
        .unwrap();
}

fn refresh(f: &Fixture) {
    f.owner
        .commit(|s| s.reconcile_dispatch_budgets_from_ledger(&f.state.dispatch, now_ms()))
        .unwrap();
}

fn positions(f: &Fixture, status: &str, debit: Option<&str>) -> i64 {
    let s = f.owner.store_guard().unwrap();
    let rows=s.conn.query_row(
        "SELECT count(*),sum(CASE WHEN state=?2 AND settled_nano IS ?3 THEN 1 ELSE 0 END),min(CAST(reserved_nano AS INTEGER))
         FROM budget_reservations WHERE dispatch_id=?1 AND turn_id='turn-1'",
        params![&f.state.dispatch,status,debit],
        |r| Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?))
    ).unwrap();
    assert!(
        rows.0 > 0 && rows.0 == rows.1,
        "expected {status} / {debit:?}, got {rows:?}"
    );
    rows.2
}

#[test]
fn r1506_only_confirmed_exit_can_apply_the_signed_estimate_and_a_late_report_supersedes_it() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = start().await;
        bind(&f);
        install(&f, &source);
        ingest(&f, FIRST, None);
        assert_eq!(amount(&f), "1311");
        refresh(&f);
        positions(&f, "reserved", None);
        stop(&f);
        positions(&f, "settled", Some("1311"));
        refresh(&f);
        positions(&f, "settled", Some("1311"));
        assert_eq!(row(&f)["records"], 1);
        assert_eq!(row(&f)["settledNano"], "1311");
        ingest(&f, FIRST, Some(44));
        positions(&f, "settled", Some("44"));
        source.revoke();
        refresh(&f);
        positions(&f, "settled", Some("44"));
    });
}

#[test]
fn r1506_late_log_releases_only_the_original_turn_and_revocation_restores_its_floor() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = start().await;
        bind(&f);
        install(&f, &source);
        stop(&f);
        positions(&f, "unknown", None);
        ingest(&f, FIRST, None);
        positions(&f, "settled", Some("1311"));
        change(&f, "UPDATE usage_records SET cache_read_tokens=9");
        refresh(&f);
        assert!(positions(&f, "unknown", None) >= 1311);
        change(&f, "UPDATE usage_records SET cache_read_tokens=10");
        refresh(&f);
        positions(&f, "settled", Some("1311"));
        source.revoke();
        refresh(&f);
        assert!(positions(&f, "unknown", None) >= 1311);
    });
}

#[test]
fn r1506_mixed_reports_replace_only_matching_prices_without_adding_the_gateway_total() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = start().await;
        assert!(deliver_with_tier(&f, NEXT, split(3, 4), Some("default")).await);
        bind(&f);
        install(&f, &source);
        ingest(&f, FIRST, None);
        stop(&f);
        positions(&f, "unknown", None);
        ingest(&f, NEXT, Some(5));
        assert_eq!(amount(&f), "1479");
        positions(&f, "settled", Some("1316"));
        refresh(&f);
        positions(&f, "settled", Some("1316"));
        source.revoke();
        refresh(&f);
        assert!(positions(&f, "unknown", None) >= 1316);
    });
}

#[test]
fn r1506_damaged_cached_estimate_wrong_session_future_log_and_unpaired_records_cannot_settle() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = priced(&source).await;
        stop(&f);
        assert_eq!(amount(&f), "1311");
        positions(&f, "unknown", None);
        change(
            &f,
            "UPDATE usage_records SET price_quality='missing_price',estimated_cost_nano=NULL",
        );
        refresh(&f);
        positions(&f, "settled", Some("1311"));
        for (bad, good) in [
            ("session_id='other'", "session_id='thread-a'"),
            (
                "observed_at_ms=observed_at_ms+300000",
                "observed_at_ms=observed_at_ms-300000",
            ),
            (
                "request_id='unmatched'",
                "request_id='resp_private_original'",
            ),
            (
                "model='unmatched'",
                "model=(SELECT target_ref FROM effects WHERE kind='model.request')",
            ),
            ("category='advisor'", "category='primary'"),
            ("estimated_cost_nano='1311'", "estimated_cost_nano=NULL"),
        ] {
            change(&f, &format!("UPDATE usage_records SET {bad}"));
            refresh(&f);
            positions(&f, "unknown", None);
            change(&f, &format!("UPDATE usage_records SET {good}"));
            refresh(&f);
            positions(&f, "settled", Some("1311"));
        }
        log(&f, "extra", "resp_unmeasured");
        refresh(&f);
        positions(&f, "unknown", None);
    });
}

#[test]
fn r1506_fenced_exit_or_a_missing_effect_stays_on_hold_despite_the_verified_ledger_rows() {
    runtime().block_on(async {
        let catalog=TestCatalog::new();
        let f=start().await;
        bind(&f);
        install(&f,&catalog);
        ingest(&f,FIRST,None);
        stop(&f);
        positions(&f,"settled",Some("1311"));
        change(&f,"UPDATE dispatches SET state='fenced'");
        refresh(&f);
        positions(&f,"unknown",None);
        change(&f,"UPDATE dispatches SET state='settled'");
        refresh(&f);
        positions(&f,"settled",Some("1311"));
        change(&f,"INSERT INTO effects(operation_id,run_id,task_id,dispatch_id,request_id,kind,
             target_ref,state,created_at,updated_at)
             SELECT 'more',run_id,task_id,dispatch_id,'other',kind,target_ref,state,created_at,updated_at
             FROM effects WHERE kind='model.request'");
        refresh(&f);
        positions(&f,"unknown",None);
    });
}

#[path = "response_window_budget_tests.rs"]
mod windows;

#[path = "response_unlogged_tests.rs"]
mod unlogged;
