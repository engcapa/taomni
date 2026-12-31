//! Exercise the in-process gateway, signed price publication, attributed
//! usage, account projection and the final budget in their original order.
use super::*;

async fn across(source: &TestCatalog, second_report: Option<u128>) -> (Fixture, i64) {
    let f = start().await;
    bind(&f);
    install(&f, source);
    ingest(&f, FIRST, None);
    assert_eq!(amount(&f), "1311");
    // A millisecond shared by the last old event and the next activation
    // would be intentionally ambiguous. Wait only for the local clock tick.
    let observed = now_ms();
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while now_ms() <= observed {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
    let switched = now_ms();
    f.owner
        .commit(|s| {
            source.publish_changed(s, &f.state.manifest.model, switched, 2, 2);
            Ok(())
        })
        .unwrap();
    assert!(deliver_with_tier(&f, NEXT, split(3, 4), Some("default")).await);
    // The second observation has no original log yet. Neither the first
    // response nor an inferred rate for the second is an all-turn price.
    assert!(amount(&f).is_null());
    ingest(&f, NEXT, second_report);
    (f, switched)
}

#[test]
fn r1526_price_both_signed_windows_once_before_and_after_supervised_stop() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let (f, _) = across(&source, None).await;
        let view = comparison(&f);
        assert_eq!(view["referenceNanoUsd"], "1562");
        assert_eq!(
            view["referenceWindows"],
            json!([
                {"requests":1,"referenceNanoUsd":"1311"},
                {"requests":1,"referenceNanoUsd":"251"}
            ])
        );
        for private in [
            "signed:fixture",
            "gateway-request",
            "fetchedAt",
            "recordKey",
        ] {
            assert!(!view.to_string().contains(private));
        }
        refresh(&f);
        positions(&f, "reserved", None);
        stop(&f);
        positions(&f, "settled", Some("1562"));
        refresh(&f);
        assert_eq!(row(&f)["settledNano"], "1562");
        source.revoke();
        refresh(&f);
        assert!(positions(&f, "unknown", None) >= 1562);
        let stale = comparison(&f);
        assert_eq!(stale["agree"], 2);
        assert!(stale.get("referenceNanoUsd").is_none());
        assert!(stale.get("referenceWindows").is_none());
    });
}

#[test]
fn r1526_measured_amounts_override_only_their_original_rows_after_a_refresh() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let (f, _) = across(&source, Some(5)).await;
        stop(&f);
        // Reference and actual debit are different by construction.
        assert_eq!(amount(&f), "1562");
        positions(&f, "settled", Some("1316"));
        ingest(&f, FIRST, Some(44));
        positions(&f, "settled", Some("49"));
        source.revoke();
        refresh(&f);
        positions(&f, "settled", Some("49"));
        assert!(amount(&f).is_null());
    });
}

#[test]
fn r1526_log_at_the_handoff_cannot_reuse_an_older_rate_or_reduce_the_existing_hold() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let (f, switched) = across(&source, None).await;
        stop(&f);
        assert_eq!(amount(&f), "1562");
        positions(&f, "settled", Some("1562"));
        change(
            &f,
            &format!(
                "UPDATE usage_records SET observed_at_ms={switched} WHERE request_id='{FIRST}'"
            ),
        );
        assert!(amount(&f).is_null());
        assert!(comparison(&f).get("referenceWindows").is_none());
        refresh(&f);
        assert!(positions(&f, "unknown", None) >= 1562);
    });
}
