//! A delayed first import and a later price revocation can produce two
//! different holds: the admitted reservation or a previously settled debit.
use super::*;

pub(super) enum History {
    WithinLimit(i64),
    OverLimitAtFirstImport,
    OverLimitAfterSettlement,
}

fn assert_each_hold(f: &Fixture, expected: i64) {
    let (all, matching): (i64, i64) = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT count(*),count(CASE WHEN reserved_nano=?2 THEN 1 END)
         FROM budget_reservations WHERE dispatch_id=?1 AND turn_id='turn-1'",
            params![&f.state.dispatch, expected.to_string()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(
        all > 0 && all == matching,
        "only {matching}/{all} scopes held {expected}"
    );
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

pub(super) fn check(history: History) {
    use crate::orchestration::usage_scanner::{CodexCumulativeCursor, parse_codex_jsonl_entry};

    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = prepared(&source).await;
        let (windows, priced) = match history {
            History::WithinLimit(count) => (count, true),
            History::OverLimitAtFirstImport => (65, false),
            History::OverLimitAfterSettlement => (64, true),
        };
        let admitted = positions(&f, "reserved", None);
        assert_eq!(admitted, 20);
        assert_each_hold(&f, admitted);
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
        assert_eq!(held, admitted);
        assert_each_hold(&f, admitted);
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
                assert_each_hold(&f, admitted);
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
        if matches!(history, History::OverLimitAfterSettlement) {
            // Same admitted hold, but this ordering has an evidenced prior debit.
            let after = f.owner.commit(|s| Ok(source.refresh(s, "signed:fixture:3", now_ms()))).unwrap();
            assert_eq!(after, original + 64);
            // An already attributed record is not a new first import. An
            // unused refresh alone must not invalidate or reprice its debit.
            refresh(&f);
            assert_eq!(amount(&f), "168");
            positions(&f, "settled", Some("168"));
        }
        source.revoke();
        for _ in 0..2 {
            refresh(&f);
            assert!(amount(&f).is_null());
            if priced {
                // Revocation cannot release the previous 168 nano-USD debit.
                assert!(positions(&f, "unknown", None) >= 168);
                assert_each_hold(&f, admitted.max(168));
            } else {
                // 65 windows at first import never supplied a debit. The earlier
                // logless display estimate is not an authority for expanding a hold.
                assert_eq!(positions(&f, "unknown", None), held);
                assert_each_hold(&f, admitted);
            }
            assert_eq!(row(&f)["records"], 1);
            assert!(row(&f)["invoice"].is_null());
        }
    });
}
