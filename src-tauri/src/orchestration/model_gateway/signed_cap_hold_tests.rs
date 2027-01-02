//! Original signed request cap, actual owner-reviewed in-process receipt,
//! confirmed-actor terminal writer and signed final charge. No provider I/O.
use super::*;
use crate::orchestration::{
    billing_ceiling::Ceiling,
    billing_identity::{INVOICE_DOMAIN, Identity},
    contract::AuthenticatedPrincipal,
    effects::EffectIntent,
    pricing_authority::tests::FlatModelQuote,
    usage_scanner::parse_claude_jsonl_entry,
};
use rusqlite::params;

fn scope(f: &Fixture) -> String {
    format!("run:{}", f.state.run)
}

async fn funded_fixture(catalog: &FlatModelQuote, signed: bool) -> Fixture {
    let mut doc = document();
    if signed {
        doc["allInRequestNanoUsd"] = json!("10");
    }
    let (f, _) = fixture_for(&std::env::current_exe().unwrap(), None, doc).await;
    f.owner
        .commit(|s| {
            let now = now_ms();
            catalog.publish(s, MODEL, now);
            // Actual claim has already reserved the signed 10*2 total.
            s.set_budget_policy(&scope(&f), 20, None, now)?;
            let login = accounts::login_for(
                s,
                f.root.path(),
                "claude-code",
                Some(&f.state.dispatch),
                now,
            )?
            .unwrap();
            s.bind_billing_identity(
                &f.state.dispatch,
                "claude-code",
                "signed-cap-session",
                Some(&login.identity),
                now,
            )?;
            s.conn
                .execute(
                    "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,
                 native_session_ref,workspace_identity,updated_at)
                 VALUES('signed-cap-session',?1,'claude-code','fixture','review',
                   'signed-cap-session','worktree',?2)",
                    params![f.state.dispatch, now],
                )
                .unwrap();
            s.record_reservation_request_link(
                &f.state.dispatch,
                "turn-1",
                Some("turn-1"),
                Some("native"),
                Some("first-request"),
                now,
            )?;
            assert_eq!(s.query_budget_status(&scope(&f))?.reserved_nano, "20");
            Ok(())
        })
        .unwrap();
    f
}

async fn known_first(f: &Fixture) {
    let (send, mut output) = open(f).await;
    send.send(frame(json!({"type":"message_start","message":{
        "id":"signed-cap-first","model":MODEL,"role":"assistant","type":"message","content":[],
        "stop_reason":null,"usage":{"input_tokens":1,"cache_read_input_tokens":0,
        "cache_creation_input_tokens":0,"output_tokens":0}
    }})))
    .await
    .unwrap();
    assert!(output.next().await.unwrap().is_ok());
    send.send(metered_end(1)).await.unwrap();
    send.send(frame(json!({"type":"message_stop"})))
        .await
        .unwrap();
    drop(send);
    assert!(output.next().await.unwrap().is_ok());
    assert!(output.next().await.is_none());
    assert_eq!(observations(f), 1);
    let now = now_ms();
    let mut parsed=parse_claude_jsonl_entry(
        &json!({"sessionId":"signed-cap-session","requestId":"first-request",
            "message":{"id":"signed-cap-first","model":MODEL,"usage":{
                "input_tokens":1,"output_tokens":1,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}),
        "review","signed-cap-fixture",1,1,now,
    ).unwrap();
    assert_eq!(parsed.len(), 1);
    let (first, measurement) = parsed.pop().unwrap();
    assert_eq!(
        first.record_key,
        "claude:review:signed-cap-session:signed-cap-first:first-request"
    );
    f.owner
        .commit(|s| {
            s.upsert_measured_usage(&first, measurement, now)?;
            let (price, quality): (String, String) = s.conn.query_row(
            "SELECT estimated_cost_nano,price_quality FROM usage_records WHERE record_key=?1",
            [&first.record_key], |r| Ok((r.get(0)?,r.get(1)?)),
        ).unwrap();
            assert_eq!((price.as_str(), quality.as_str()), ("3", "priced"));
            Ok(())
        })
        .unwrap();
}

async fn interrupted_second(f: &Fixture) -> String {
    let (send, mut output) = open(f).await;
    send.send(first()).await.unwrap();
    assert!(output.next().await.unwrap().is_ok());
    // R166 original transport termination path, before any metering receipt.
    drop(output);
    tokio::time::timeout(Duration::from_secs(3), send.closed())
        .await
        .unwrap();
    assert_eq!(f.call("main", Value::Null).unwrap()["status"], "unknown");
    assert_eq!(observations(f), 1);
    let s = f.owner.store_guard().unwrap();
    let (first, unknown): (i64, i64) = s
        .conn
        .query_row(
            "SELECT count(*) FILTER(WHERE state='confirmed'),count(*) FILTER(WHERE state='unknown')
         FROM effects WHERE dispatch_id=?1 AND kind='model.request'",
            [&f.state.dispatch],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((first, unknown), (1, 1));
    s.conn.query_row(
        "SELECT operation_id FROM effects WHERE dispatch_id=?1 AND kind='model.request' AND state='unknown'",
        [&f.state.dispatch],|r|r.get(0),
    ).unwrap()
}

fn confirmed_cancellation(f: &Fixture) {
    // Disposable store fixture of the supervisor_terminal confirmed-exit
    // writer. A process observation is not simulated as a monetary receipt.
    f.owner.commit(|s| {
        let now = now_ms();
        assert_eq!(s.conn.execute(
            "UPDATE sessions SET liveness='exited_reclaimed', foreground_state='cancelled', updated_at=?2 WHERE dispatch_id=?1",
            params![f.state.dispatch,now],
        ).unwrap(),1);
        assert_eq!(s.conn.execute(
            "UPDATE dispatches SET state='settled',outcome='cancelled',slot_held=0,settled_at=?2
             WHERE id=?1 AND state IN ('starting','active','stopping')",
            params![f.state.dispatch,now],
        ).unwrap(),1);
        assert_eq!(s.conn.execute(
            "UPDATE tasks SET state='cancelled',active_dispatch_id=NULL,failure_reason='INTERRUPTED',
             revision=revision+1,updated_at=?2 WHERE id=?1 AND active_dispatch_id=?3",
            params![f.state.task,now,f.state.dispatch],
        ).unwrap(),1);
        s.settle_dispatch_budgets(&f.state.dispatch,"settled",now)
    }).unwrap();
}

fn retained_hold(f: &Fixture) {
    f.owner
        .commit(|s| {
            let status = s.query_budget_status(&scope(f))?;
            assert_eq!(
                (status.settled_nano.as_str(), status.unknown_nano.as_str()),
                ("0", "20")
            );
            assert_eq!(status.total_committed_nano, "20");
            assert!(status.blocked && status.warned_80);
            let usage: (String, String, i64, i64) = s
                .conn
                .query_row(
                    "SELECT estimated_cost_nano,price_quality,input_tokens,output_tokens
             FROM usage_records WHERE record_key='claude:review:signed-cap-session:signed-cap-first:first-request'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .unwrap();
            assert_eq!(usage, ("3".into(), "priced".into(), 1, 1));
            assert!(
                s.reserve_budget_turn(&scope(f), "next", "turn-1", Some(17), true, now_ms())
                    .is_err()
            );
            Ok(())
        })
        .unwrap();
}

#[test]
fn r3106_partial_signed_first_charge_never_releases_unmetered_second_request() {
    runtime().block_on(async {
        let catalog = FlatModelQuote::new();
        let f = funded_fixture(&catalog, true).await;
        known_first(&f).await;
        interrupted_second(&f).await;
        confirmed_cancellation(&f);
        retained_hold(&f);
        f.owner
            .commit(|s| s.reconcile_dispatch_budgets_from_ledger(&f.state.dispatch, now_ms()))
            .unwrap();
        retained_hold(&f);
    });
}

#[test]
fn r3107_generic_effect_reconciliation_is_not_a_final_signed_charge() {
    runtime().block_on(async {
        for confirmed in [false, true] {
            let catalog = FlatModelQuote::new();
            let f = funded_fixture(&catalog, true).await;
            known_first(&f).await;
            let op = interrupted_second(&f).await;
            confirmed_cancellation(&f);
            f.owner
                .commit(|s| {
                    s.reconcile(&f.state.task, &op, confirmed, "desktop:main", now_ms())?;
                    s.reconcile_dispatch_budgets_from_ledger(&f.state.dispatch, now_ms())
                })
                .unwrap();
            retained_hold(&f);
        }
    });
}

#[test]
fn r3108_complete_verified_signed_turn_resolves_hold_and_preserves_breach_and_credit() {
    runtime().block_on(async {
        let catalog=FlatModelQuote::new();
        let f=funded_fixture(&catalog, true).await;
        known_first(&f).await;
        interrupted_second(&f).await;
        confirmed_cancellation(&f);
        retained_hold(&f);
        let signer=SigningKey::from_bytes(&[31;32]);
        let at=now_ms();
        let actor=AuthenticatedPrincipal::desktop_human("main",at);
        let identity: Identity = {
            let s=f.owner.store_guard().unwrap();
            let raw:String=s.conn.query_row(
                "SELECT identity_json FROM billing_identities WHERE dispatch_id=?1",
                [&f.state.dispatch],|r|r.get(0),
            ).unwrap();
            serde_json::from_str(&raw).unwrap()
        };
        let mut bill=json!({"identity":identity,"profileGeneration":"g","dispatchId":f.state.dispatch,
            "reservationTurnId":"turn-1","nativeSession":"signed-cap-session","nativeTurn":"native",
            "receiptId":"whole-signed-cap-turn","revision":1,"cycleStartMs":at-120_000,
            "cycleEndMs":at+120_000,"meteredAtMs":at,"issuedAtMs":at,"currency":"USD",
            "grossNano":"7","discountNano":"0","totalNano":"7"});
        for (rev,total,breached) in [(1,"7",false),(2,"25",true),(3,"8",true)] {
            bill["revision"]=json!(rev);
            bill["grossNano"]=json!(total);
            bill["totalNano"]=json!(total);
            let payload=bill.to_string();
            let signature=signer.sign(&[INVOICE_DOMAIN,payload.as_bytes()].concat());
            let raw=json!({"payload":payload,"signatureHex":hex::encode(signature.to_bytes())}).to_string();
            f.owner.commit(|s| {
                let result=s.import_statement(&actor,&json!({"statement":raw}),false,now_ms())?.1;
                assert_eq!(result["ceiling"]["breached"],breached);
                assert_eq!(result["held"],false);
                let status=s.query_budget_status(&scope(&f))?;
                assert_eq!(status.settled_nano,total);
                assert_eq!(status.unknown_nano,"0");
                assert_eq!(s.verify_charge_issuer(&identity).is_err(),breached);
                Ok(())
            }).unwrap();
        }
    });
}

#[test]
fn r3110_complete_known_request_is_not_an_unmetered_reservation() {
    runtime().block_on(async {
        let catalog = FlatModelQuote::new();
        let f = funded_fixture(&catalog, true).await;
        known_first(&f).await;
        confirmed_cancellation(&f);
        f.owner
            .commit(|s| {
                let status = s.query_budget_status(&scope(&f))?;
                assert_eq!(status.settled_nano, "3");
                assert_eq!(status.unknown_nano, "0");
                assert!(
                    s.reserve_budget_turn(&scope(&f), "next", "turn-1", Some(17), true, now_ms())
                        .is_ok()
                );
                Ok(())
            })
            .unwrap();
    });
}

#[test]
fn r3109_exact_later_resume_epoch_does_not_freeze_an_earlier_known_signed_turn() {
    runtime().block_on(async {
        let catalog=FlatModelQuote::new();
        let f=funded_fixture(&catalog,true).await;
        known_first(&f).await;
        // No real resumed process. Seed the exact independently funded,
        // admitted second epoch and its separately approved original send.
        // Never rewrite an earlier immutable pin or receipt.
        f.owner.commit(|s| {
            let now=now_ms();
            s.set_budget_policy(&scope(&f),40,None,now)?;
            let (raw,witness):(String,String)=s.conn.query_row(
                "SELECT p.identity_json,c.proof_digest FROM dispatch_billing_pins p
                 JOIN model_turn_ceilings c ON c.dispatch_id=p.dispatch_id
                   AND p.epoch=1 AND c.turn_id='turn-1' WHERE p.dispatch_id=?1",
                [&f.state.dispatch],|r|Ok((r.get(0)?,r.get(1)?)),
            ).unwrap();
            let identity:Identity=serde_json::from_str(&raw).unwrap();
            let cap=Ceiling::from_proof(&identity,"10",2)?;
            s.conn.execute("UPDATE dispatches SET epoch=2 WHERE id=?1",[&f.state.dispatch]).unwrap();
            s.append_event(Some(&f.state.run),&f.state.dispatch,2,"dispatch.resumed",
                &json!({"dispatchId":f.state.dispatch,"taskId":f.state.task,"epoch":2}),now).unwrap();
            s.conn.execute(
                "INSERT INTO dispatch_billing_pins(dispatch_id,epoch,profile_generation,identity_json,verified_at_ms)
                 VALUES(?1,2,'g',?2,?3)",params![f.state.dispatch,raw,now],
            ).unwrap();
            s.bind_model_ceiling(&f.state.dispatch,2,&identity,&cap,&witness)?;
            let scopes:Vec<String>=s.conn.prepare(
                "SELECT scope_key FROM budget_reservations WHERE dispatch_id=?1 AND turn_id='turn-1'"
            ).unwrap().query_map([&f.state.dispatch],|r|r.get(0)).unwrap()
                .collect::<rusqlite::Result<_>>().unwrap();
            assert!(!scopes.is_empty());
            for scope in scopes {
                s.reserve_budget_turn(&scope,&f.state.dispatch,"resume-2",Some(20),true,now)?;
            }
            let op="signed-second-epoch";
            let intent=EffectIntent {operation_id:op.into(),run_id:f.state.run.clone(),task_id:f.state.task.clone(),
                dispatch_id:f.state.dispatch.clone(),request_id:"second-owner-review".into(),
                kind:"model.request".into(),target_ref:MODEL.into()};
            s.prepare_effect("desktop:main","model.approve_once.v1",&intent,now)?;
            s.mark_effect_dispatched(op,now)?;
            s.append_event(Some(&f.state.run),&f.state.dispatch,2,"model.dispatched",
                &json!({"operationId":op}),now).unwrap();
            s.conn.execute(
                "UPDATE effects SET state='unknown',updated_at=?2 WHERE operation_id=?1 AND state='dispatched'",
                params![op,now],
            ).unwrap();
            s.conn.execute("UPDATE audit_log SET result='unknown' WHERE operation_id=?1",[op]).unwrap();
            s.append_event(None,op,1,"model.receipt",&json!({"operationId":op,"status":"unknown"}),now).unwrap();
            Ok(())
        }).unwrap();
        confirmed_cancellation(&f);
        f.owner.commit(|s| {
            let status=s.query_budget_status(&scope(&f))?;
            assert_eq!(status.settled_nano,"3");
            assert_eq!(status.unknown_nano,"20");
            Ok(())
        }).unwrap();
    });
}

#[test]
fn r3110_unsigned_reserve_contract_is_not_reclassified_as_signed_ceiling() {
    runtime().block_on(async {
        let catalog = FlatModelQuote::new();
        let f = funded_fixture(&catalog, false).await;
        known_first(&f).await;
        interrupted_second(&f).await;
        confirmed_cancellation(&f);
        let s = f.owner.store_guard().unwrap();
        let count: i64 = s
            .conn
            .query_row(
                "SELECT count(*) FROM model_turn_ceilings WHERE dispatch_id=?1",
                [&f.state.dispatch],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 0);
        // The separate reserve-mode policy is not being changed here.
        let prior = s.query_budget_status(&scope(&f)).unwrap();
        assert_eq!(
            (prior.settled_nano.as_str(), prior.unknown_nano.as_str()),
            ("3", "0")
        );
    });
}

#[test]
fn r3107_unknown_receipt_wall_rollback_does_not_erase_durable_send_sequence() {
    runtime().block_on(async {
        let catalog = FlatModelQuote::new();
        let f = funded_fixture(&catalog, true).await;
        known_first(&f).await;
        let op = interrupted_second(&f).await;
        f.owner
            .commit(|s| {
                // Disposable time fixture: Receipt::finish samples wall time
                // independently before acquiring the writer, so its original
                // durable receipt can be one millisecond earlier than send.
                // Retain its true seq, original operation and generation.
                let created: i64 = s
                    .conn
                    .query_row(
                        "SELECT created_at FROM effects WHERE operation_id=?1",
                        [&op],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert_eq!(s.conn.execute(
                "UPDATE events SET created_at=?2 WHERE entity_id=?1 AND event_type='model.receipt'",
                params![op,created-1],
            ).unwrap(),1);
                assert_eq!(s.conn.execute(
                "UPDATE effects SET updated_at=?2 WHERE operation_id=?1 AND state='unknown'",
                params![op,created-1],
            ).unwrap(),1);
                s.reconcile(&f.state.task, &op, true, "desktop:main", now_ms())?;
                Ok(())
            })
            .unwrap();
        confirmed_cancellation(&f);
        retained_hold(&f);
    });
}

async fn confirmed_without_meter(f: &Fixture, message: &str) {
    let (send, mut output) = open(f).await;
    send.send(frame(json!({"type":"message_start","message":{
        "id":message,"model":MODEL,"role":"assistant","type":"message","content":[],
        "stop_reason":null
    }})))
    .await
    .unwrap();
    assert!(output.next().await.unwrap().is_ok());
    send.send(end()).await.unwrap();
    send.send(frame(json!({"type":"message_stop"})))
        .await
        .unwrap();
    drop(send);
    assert!(output.next().await.unwrap().is_ok());
    assert!(output.next().await.is_none());
    assert_eq!(f.call("main", Value::Null).unwrap()["status"], "confirmed");
    let s = f.owner.store_guard().unwrap();
    let (receipts, missing): (i64, i64) = s
        .conn
        .query_row(
            "SELECT count(*),count(*) FILTER(WHERE input_tokens IS NULL AND output_tokens IS NULL)
         FROM model_response_usage WHERE dispatch_id=?1",
            [&f.state.dispatch],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((receipts, missing), (2, 1));
}

fn later_second_log(f: &Fixture, message: &str) {
    let now = now_ms();
    let mut parsed=parse_claude_jsonl_entry(
        &json!({"sessionId":"signed-cap-session","requestId":"second-request",
            "message":{"id":message,"model":MODEL,"usage":{
                "input_tokens":1,"output_tokens":1,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}),
        "review","signed-cap-fixture",1,2,now,
    ).unwrap();
    assert_eq!(parsed.len(), 1);
    let (log, measurement) = parsed.pop().unwrap();
    f.owner
        .commit(|s| {
            s.record_reservation_request_link(
                &f.state.dispatch,
                "turn-1",
                Some("turn-1"),
                Some("native"),
                Some("second-request"),
                now,
            )?;
            s.upsert_measured_usage(&log, measurement, now)
        })
        .unwrap();
}

#[test]
fn r3108_confirmed_missing_meter_retains_hold_even_after_exact_priced_log() {
    runtime().block_on(async {
        for (response, log) in [
            ("signed-cap-second", "other-response"),
            ("signed-cap:second", "signed-cap:second"),
            ("signed-cap-second", "signed-cap-second"),
        ] {
            let catalog = FlatModelQuote::new();
            let f = funded_fixture(&catalog, true).await;
            known_first(&f).await;
            confirmed_without_meter(&f, response).await;
            confirmed_cancellation(&f);
            retained_hold(&f);
            later_second_log(&f, log);
            // The exact scanner key and accepted price prove the observed
            // subtotal. They do not attest terminal counts for the originally
            // missing response meter.
            retained_hold(&f);
            let s = f.owner.store_guard().unwrap();
            let (records, known): (i64, i64) = s
                .conn
                .query_row(
                    "SELECT count(*),sum(CAST(estimated_cost_nano AS INTEGER)) FROM usage_records
                 WHERE dispatch_id=?1 AND usage_quality='confirmed' AND price_quality='priced'",
                    [&f.state.dispatch],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            assert_eq!((records, known), (2, 6));
        }
    });
}

#[test]
fn r3108_missing_meter_claude_defaulted_or_explicit_zero_needs_full_statement() {
    runtime().block_on(async {
        for (input, output, expected) in [
            (None, None, "0"),
            (Some(1), None, "1"),
            (None, Some(1), "2"),
            (Some(1), Some(0), "1"),
            (Some(0), Some(1), "2"),
        ] {
            let catalog = FlatModelQuote::new();
            let f = funded_fixture(&catalog, true).await;
            known_first(&f).await;
            confirmed_without_meter(&f, "signed-cap-second").await;
            confirmed_cancellation(&f);
            retained_hold(&f);
            let now = now_ms();
            let mut raw = json!({"sessionId":"signed-cap-session","requestId":"second-request",
                "message":{"id":"signed-cap-second","model":MODEL,"usage":{
                    "cache_read_input_tokens":0,"cache_creation_input_tokens":0}}});
            if let Some(n) = input {
                raw["message"]["usage"]["input_tokens"] = json!(n);
            }
            if let Some(n) = output {
                raw["message"]["usage"]["output_tokens"] = json!(n);
            }
            let mut parsed =
                parse_claude_jsonl_entry(&raw, "review", "signed-cap-fixture", 1, 2, now).unwrap();
            assert_eq!(parsed.len(), 1);
            let (log, measurement) = parsed.pop().unwrap();
            assert_eq!(log.non_cached_input, input.unwrap_or(0));
            assert_eq!(log.output, output.unwrap_or(0));
            assert_eq!(log.usage_quality, "confirmed");
            f.owner
                .commit(|s| {
                    s.record_reservation_request_link(
                        &f.state.dispatch,
                        "turn-1",
                        Some("turn-1"),
                        Some("native"),
                        Some("second-request"),
                        now,
                    )?;
                    s.upsert_measured_usage(&log, measurement, now)?;
                    let amount: String = s
                        .conn
                        .query_row(
                            "SELECT estimated_cost_nano FROM usage_records WHERE record_key=?1",
                            [&log.record_key],
                            |r| r.get(0),
                        )
                        .unwrap();
                    // Keep the existing accepted reference observation. It
                    // cannot, by itself, establish complete second metering.
                    assert_eq!(amount, expected);
                    Ok(())
                })
                .unwrap();
            retained_hold(&f);
        }
    });
}
