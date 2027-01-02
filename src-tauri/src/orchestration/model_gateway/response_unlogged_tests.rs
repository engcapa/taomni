//! Isolated gateway body, real response journal and in-memory price
//! verification. No worker or provider connection is required.
use super::*;

#[path = "response_logless_overlap_tests.rs"]
mod overlap;

async fn prepared(source: &TestCatalog) -> Fixture {
    let (f, _) = fixture_for(
        &std::env::current_exe().unwrap(),
        None,
        responses_tests::config(),
    )
    .await;
    install(&f, source);
    f
}

async fn held(source: &TestCatalog) -> Fixture {
    let f = prepared(source).await;
    assert!(deliver_with_tier(&f, FIRST, split(3, 4), Some("flex")).await);
    bind(&f);
    f
}

fn estimate(f: &Fixture) -> Value {
    let view = row(f);
    for hidden in [
        "signed:fixture",
        "codex_pricing_window_id",
        "windowId",
        "operationId",
    ] {
        assert!(!view.to_string().contains(hidden));
    }
    view["gatewayUsage"]["responsesEstimate"].clone()
}

fn pin(f: &Fixture) -> Option<i64> {
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT codex_pricing_window_id FROM model_response_usage ORDER BY seq LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

fn replace_catalog(f: &Fixture, source: &TestCatalog) -> i64 {
    f.owner
        .commit(|s| Ok(source.publish_changed(s, &f.state.manifest.model, now_ms(), 2, 2)))
        .unwrap()
}

#[test]
fn r1536_original_meter_is_a_separate_estimate_and_cannot_release_or_debit_a_hold() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = held(&source).await;
        let prior = positions(&f, "reserved", None);
        assert!(pin(&f).is_some());
        assert_eq!(estimate(&f), json!({"referenceNanoUsd":"1311"}));
        let view = row(&f);
        assert_eq!(view["records"], 0);
        assert!(view["invoice"].is_null());
        assert!(view["gatewayUsage"].get("responsesComparison").is_none());
        assert_eq!(positions(&f, "reserved", None), prior);
        stop(&f);
        let retained = positions(&f, "unknown", None);
        assert_eq!(estimate(&f), json!({"referenceNanoUsd":"1311"}));
        refresh(&f);
        assert_eq!(positions(&f, "unknown", None), retained);
        ingest(&f, FIRST, None);
        assert!(estimate(&f).is_null());
        assert_eq!(amount(&f), "1311");
        positions(&f, "settled", Some("1311"));
    })
}

#[test]
fn r1536_dispatch_chooses_the_window_even_if_prices_change_before_the_first_byte() {
    runtime().block_on(async{
        let source=TestCatalog::new();
        let f=prepared(&source).await;
        let original=f.owner.store_guard().unwrap().latest_pricing_snapshot().window_id.unwrap();
        let (send,mut output)=open_projection(&f,responses_tests::projected()).await;
        assert_ne!(replace_catalog(&f,&source),original);
        let mut frames=responses_tests::events();
        frames[0]["response"]["id"]=json!(FIRST);
        frames[2]["response"]["id"]=json!(FIRST);
        frames[2]["response"]["usage"]=json!({"input_tokens":100,"input_tokens_details":split(3,4),
            "output_tokens":11,"output_tokens_details":{"reasoning_tokens":4},"total_tokens":111});
        frames[0]["response"]["service_tier"]=json!("priority");
        frames[2]["response"]["service_tier"]=json!("flex");
        send.send(frames.into_iter().flat_map(frame).collect::<Vec<_>>().into()).await.unwrap();
        drop(send);
        while let Some(chunk)=output.next().await {chunk.unwrap();}
        bind(&f);
        assert_eq!(pin(&f),Some(original));
        assert_eq!(estimate(&f),json!({"referenceNanoUsd":"1311"}));
        source.revoke();
        assert!(estimate(&f).is_null());
    })
}

#[test]
fn r1536_a_catalog_imported_after_the_request_does_not_backfill_any_price() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = start().await;
        bind(&f);
        assert!(pin(&f).is_none());
        install(&f, &source);
        assert!(pin(&f).is_none());
        assert!(estimate(&f).is_null());
        assert!(deliver_with_tier(&f, NEXT, split(3, 4), Some("default")).await);
        assert!(estimate(&f).is_null());
        stop(&f);
        positions(&f, "unknown", None);
    })
}

#[test]
fn r1536_incomplete_meter_or_another_unresolved_effect_never_yields_a_partial_amount() {
    runtime().block_on(async{
        let source=TestCatalog::new();
        let f=held(&source).await;
        assert!(deliver_with_tier(&f,NEXT,split(3,4),None).await);
        assert!(estimate(&f).is_null());
        let other=held(&source).await;
        assert!(estimate(&other).is_object());
        change(&other,"INSERT INTO effects(operation_id,run_id,task_id,dispatch_id,request_id,kind,
             target_ref,state,created_at,updated_at)
             SELECT 'more',run_id,task_id,dispatch_id,'other',kind,target_ref,state,created_at,updated_at
             FROM effects WHERE kind='model.request'");
        assert!(estimate(&other).is_null());
    })
}

#[test]
fn r1536_later_log_bound_to_a_different_refresh_cannot_charge_the_request_at_that_price() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = held(&source).await;
        let original = pin(&f).unwrap();
        assert_ne!(replace_catalog(&f, &source), original);
        stop(&f);
        ingest(&f, FIRST, None);
        assert!(estimate(&f).is_null());
        assert_eq!(comparison(&f)["agree"], 1);
        assert!(amount(&f).is_null());
        positions(&f, "unknown", None);
    })
}

#[test]
fn r1536_each_fully_measured_request_has_its_own_actual_tier_and_window() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = held(&source).await;
        let observed = now_ms();
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while now_ms() <= observed {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();
        replace_catalog(&f, &source);
        assert!(deliver_with_tier(&f, NEXT, split(3, 4), Some("default")).await);
        assert_eq!(
            estimate(&f),
            json!({"referenceNanoUsd":"1562","referenceWindows":[
                {"requests":1,"referenceNanoUsd":"1311"},{"requests":1,"referenceNanoUsd":"251"}
            ]})
        );
        // One late independent row neither proves both nor justifies using
        // gateway-only pricing in place of the now-incomplete comparison.
        ingest(&f, NEXT, None);
        assert!(estimate(&f).is_null());
        assert!(amount(&f).is_null());
        stop(&f);
        positions(&f, "unknown", None);
    })
}

async fn unused_edition(f: &Fixture, source: &TestCatalog) {
    unused_refreshes(f, source, 0).await
}

async fn unused_refreshes(f: &Fixture, source: &TestCatalog, repeats: i64) {
    let observed = now_ms();
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while now_ms() <= observed {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
    f.owner
        .commit(|s| {
            source.publish_changed(s, &f.state.manifest.model, observed + 1, 2, 999);
            Ok(())
        })
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while now_ms() <= observed + 1 + repeats {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
    f.owner
        .commit(|s| {
            for offset in 1..=repeats {
                source.refresh(s, "signed:fixture:2", observed + 1 + offset);
            }
            source.publish_changed(s, &f.state.manifest.model, now_ms(), 3, 3);
            Ok(())
        })
        .unwrap();
    assert!(deliver_with_tier(f, NEXT, split(3, 4), Some("default")).await);
}

#[test]
fn r1548_unlogged_turn_keeps_the_full_hold_across_verified_unused_editions() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = held(&source).await;
        let before = positions(&f, "reserved", None);
        unused_edition(&f, &source).await;
        assert_eq!(
            estimate(&f),
            json!({"referenceNanoUsd":"1645","referenceWindows":[
                {"requests":1,"referenceNanoUsd":"1311"},
                {"requests":1,"referenceNanoUsd":"334","afterUnusedRefresh":true}
            ]})
        );
        assert_eq!(positions(&f, "reserved", None), before);
        stop(&f);
        refresh(&f);
        assert_eq!(positions(&f, "unknown", None), before);
        source.revoke();
        assert!(estimate(&f).is_null());
        assert_eq!(positions(&f, "unknown", None), before);
    })
}

#[test]
fn r1549_complete_logs_price_only_the_used_windows_once_after_exit() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = held(&source).await;
        ingest(&f, FIRST, None);
        unused_edition(&f, &source).await;
        assert!(estimate(&f).is_null());
        assert!(amount(&f).is_null());
        ingest(&f, NEXT, None);
        assert_eq!(amount(&f), "1645");
        assert_eq!(
            comparison(&f)["referenceWindows"][1]["afterUnusedRefresh"],
            true
        );
        refresh(&f);
        positions(&f, "reserved", None);
        stop(&f);
        positions(&f, "settled", Some("1645"));
        refresh(&f);
        positions(&f, "settled", Some("1645"));
    })
}

async fn successor_window(f: &Fixture, source: &TestCatalog) {
    let cutover = now_ms() + 1;
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while now_ms() < cutover {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
    source.transfer(cutover, 1, 1);
    f.owner
        .commit(|s| {
            source.successor_price(s, &f.state.manifest.model, cutover, 1, 3);
            Ok(())
        })
        .unwrap();
    assert!(deliver_with_tier(f, NEXT, split(3, 4), Some("default")).await);
}

#[test]
fn r1599_issuer_transition_estimate_never_releases_an_unlogged_hold() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = held(&source).await;
        let before = positions(&f, "reserved", None);
        successor_window(&f, &source).await;
        let view = estimate(&f);
        assert_eq!(
            view,
            json!({"referenceNanoUsd":"1645","referenceWindows":[
                {"requests":1,"referenceNanoUsd":"1311"},
                {"requests":1,"referenceNanoUsd":"334","afterIssuerChange":true}
            ]})
        );
        assert!(!row(&f).to_string().contains("successor"));
        stop(&f);
        refresh(&f);
        assert_eq!(positions(&f, "unknown", None), before);
        source.revoke();
        assert!(estimate(&f).is_null());
        assert_eq!(positions(&f, "unknown", None), before);
    })
}

#[test]
fn r1599_cross_issuer_budget_waits_for_unique_logs_and_respects_each_report() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = held(&source).await;
        ingest(&f, FIRST, Some(44));
        successor_window(&f, &source).await;
        assert!(estimate(&f).is_null());
        assert!(amount(&f).is_null());
        positions(&f, "reserved", None);
        ingest(&f, NEXT, None);
        assert_eq!(
            comparison(&f)["referenceWindows"][1]["afterIssuerChange"],
            true
        );
        assert_eq!(amount(&f), "1645");
        refresh(&f);
        positions(&f, "reserved", None);
        stop(&f);
        positions(&f, "settled", Some("378"));
        refresh(&f);
        positions(&f, "settled", Some("378"));
        ingest(&f, NEXT, Some(55));
        positions(&f, "settled", Some("99"));
        source.revoke();
        refresh(&f);
        positions(&f, "settled", Some("99"));
    })
}

#[test]
fn r1739_repeated_refreshes_keep_a_logless_turn_on_hold_even_after_shutdown() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = held(&source).await;
        let before = positions(&f, "reserved", None);
        unused_refreshes(&f, &source, 30).await;
        assert_eq!(
            estimate(&f),
            json!({"referenceNanoUsd":"1645","referenceWindows":[
                {"requests":1,"referenceNanoUsd":"1311"},
                {"requests":1,"referenceNanoUsd":"334","afterUnusedRefresh":true}
            ]})
        );
        assert_eq!(positions(&f, "reserved", None), before);
        stop(&f);
        refresh(&f);
        assert_eq!(positions(&f, "unknown", None), before);
        assert_eq!(estimate(&f)["referenceNanoUsd"], "1645");
    })
}

#[test]
fn r1739_late_reconciliation_of_a_long_journal_requires_all_actual_log_rows_and_exit() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = held(&source).await;
        ingest(&f, FIRST, None);
        unused_refreshes(&f, &source, 30).await;
        assert!(estimate(&f).is_null());
        assert!(amount(&f).is_null());
        positions(&f, "reserved", None);
        ingest(&f, NEXT, None);
        assert_eq!(amount(&f), "1645");
        refresh(&f);
        positions(&f, "reserved", None);
        stop(&f);
        positions(&f, "settled", Some("1645"));
        refresh(&f);
        positions(&f, "settled", Some("1645"));
    })
}

#[test]
fn r2860_delayed_original_jsonl_replaces_a_logless_estimate_once_after_an_adjacent_price_refresh() {
    delayed_original_jsonl(2, true);
}

#[test]
fn r2890_delayed_first_log_still_settles_at_the_original_price_across_64_windows() {
    delayed_original_jsonl(64, true);
}

#[test]
fn r2890_a_65th_window_keeps_the_full_hold_even_when_all_logged_counts_agree() {
    delayed_original_jsonl(65, false);
}

async fn delayed_refreshes(f: &Fixture, source: &TestCatalog, observed: i64, windows: i64) -> i64 {
    use std::time::Duration;

    // Use one fixed timeline after confirmation. Wait for its final
    // timestamp before publishing, without relying on per-write latency.
    let last = observed + windows - 1;
    tokio::time::timeout(Duration::from_secs(2), async {
        while let Ok(remaining) = u64::try_from(last - now_ms()) {
            tokio::time::sleep(Duration::from_millis(remaining + 1)).await;
        }
    })
    .await
    .unwrap();
    if windows == 2 {
        return replace_catalog(f, source);
    }
    f.owner
        .commit(|s| {
            let model = &f.state.manifest.model;
            source.publish_changed(s, model, observed + 1, 2, 2);
            for at in observed + 2..last {
                source.refresh(s, "signed:fixture:2", at);
            }
            Ok(source.publish_changed(s, model, last, 3, 3))
        })
        .unwrap()
}

fn delayed_original_jsonl(windows: i64, priced: bool) {
    use crate::orchestration::usage_scanner::{CodexCumulativeCursor, parse_codex_jsonl_entry};

    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = prepared(&source).await;
        // The default tier costs 168 nano-USD in the first window.
        // Neither a 251 nor a 334 nano-USD refresh can price this request.
        assert!(deliver_with_tier(&f, FIRST, split(3, 4), Some("default")).await);
        bind(&f);
        // A prompt was accepted but no live usage reached the supervisor.
        change(
            &f,
            "UPDATE reservation_request_links SET provider_request_id='' WHERE provider_request_id='resp_private_original'",
        );
        let original = pin(&f).unwrap();
        let observed = now_ms();
        let latest = delayed_refreshes(&f, &source, observed, windows).await;
        assert_ne!(latest, original);
        assert_eq!(latest - original + 1, windows);
        stop(&f);
        let held = positions(&f, "unknown", None);
        assert_eq!(estimate(&f)["referenceNanoUsd"], "168");

        let line = json!({
            "thread_id":"thread-a", "turn_id":"native-a", "response_id":FIRST,
            "timestamp_ms":observed, "model":f.state.manifest.model, "input_tokens":100,
            "cached_input_tokens":10, "cache_write_input_tokens":7, "output_tokens":11,
            "reasoning_output_tokens":4, "total_tokens":111
        });
        for _ in 0..2 {
            let now = now_ms();
            let record = parse_codex_jsonl_entry(
                &line, "review", "file", 1, 1, &mut CodexCumulativeCursor::default(), now,
            ).unwrap().pop().unwrap();
            assert!(record.dispatch_id.is_none());
            f.owner.commit(|s| s.upsert_measured_usage(&record, Basis::Total, now)).unwrap();
            refresh(&f);
            assert!(estimate(&f).is_null());
            assert_eq!(comparison(&f)["agree"], 1);
            if priced {
                assert_eq!(amount(&f), "168");
                positions(&f, "settled", Some("168"));
            } else {
                assert!(amount(&f).is_null());
                assert_eq!(positions(&f, "unknown", None), held);
            }
            assert_eq!(row(&f)["records"], 1);
            assert!(row(&f)["invoice"].is_null());
            let store = f.owner.store_guard().unwrap();
            assert_eq!(store.latest_pricing_snapshot().window_id, Some(latest));
            let recorded: i64 = store.conn.query_row(
                "SELECT pricing_window_id FROM usage_records WHERE record_key=?1
                 AND observed_at_ms=?2 AND price_quality='missing_price'
                 AND estimated_cost_nano IS NULL AND reported_cost_nano IS NULL",
                params![record.record_key, observed], |r| r.get(0),
            ).unwrap();
            assert_eq!(recorded, if priced { original } else { latest });
        }
        source.revoke();
        refresh(&f);
        assert!(amount(&f).is_null());
        assert!(positions(&f, "unknown", None) >= 168);
    });
}
