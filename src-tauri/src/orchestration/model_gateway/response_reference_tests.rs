//! Verify pricing in the original account view with the actual in-process
//! Responses measurement and an independent signed price catalog.
use super::*;
use crate::orchestration::pricing_authority::tests::responses::TestCatalog;

fn attach(f: &Fixture, source: &TestCatalog, seq: u32, key: &str) {
    f.owner
        .commit(|s| {
            let at = now_ms() - 120_000;
            let model = &f.state.manifest.model;
            let window = source.publish(s, model, at, seq);
            assert_eq!(
                s.conn
                    .execute(
                        "UPDATE usage_records SET model=?1,pricing_version=?2,pricing_window_id=?3,
                estimated_cost_nano='9999999999' WHERE record_key=?4",
                        params![model, format!("signed:fixture:{seq}"), window, key],
                    )
                    .unwrap(),
                1
            );
            Ok(())
        })
        .unwrap();
}

async fn priced(source: &TestCatalog) -> Fixture {
    let f = start().await;
    bind(&f);
    log(&f, "one", FIRST);
    attach(&f, source, 1, "one");
    f
}

fn amount(f: &Fixture) -> Value {
    comparison(f)["referenceNanoUsd"].clone()
}

#[test]
fn r1491_confirmed_counters_and_signed_actual_tier_give_only_a_reference_in_the_owner_view() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = priced(&source).await;
        let before = row(&f);
        let mut expected = agreed();
        expected["referenceNanoUsd"] = json!("1311");
        assert_eq!(comparison(&f), expected);
        assert!(!before.to_string().contains("signed:fixture"));
        assert!(!before.to_string().contains("9999999999"));
        assert!(account_page(&f, "side").is_err());
        source.revoke();
        assert_eq!(comparison(&f), agreed());
        let after = row(&f);
        for key in [
            "scopes",
            "maxHoldNano",
            "settledNano",
            "status",
            "invoice",
            "records",
        ] {
            assert_eq!(before[key], after[key]);
        }
        assert_eq!(observations(&f), 1);
    });
}

#[test]
fn r1491_exact_model_observation_and_original_window_are_required_even_for_an_equal_log() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        let f = priced(&source).await;
        assert_eq!(amount(&f), "1311");
        change(&f, "UPDATE usage_records SET model=model||'-other'");
        assert_eq!(comparison(&f), agreed());
        change(
            &f,
            "UPDATE usage_records SET model=substr(model,1,length(model)-6)",
        );
        assert_eq!(amount(&f), "1311");
        change(
            &f,
            "UPDATE usage_records SET observed_at_ms=observed_at_ms+700000",
        );
        assert_eq!(comparison(&f), agreed());
        change(
            &f,
            "UPDATE usage_records SET observed_at_ms=observed_at_ms-700000",
        );
        f.owner
            .commit(|s| {
                let id = source.publish(s, &f.state.manifest.model, now_ms() + 1000, 2);
                assert_eq!(
                    s.conn
                        .execute("UPDATE usage_records SET pricing_window_id=?1", [id])
                        .unwrap(),
                    1
                );
                Ok(())
            })
            .unwrap();
        assert_eq!(comparison(&f), agreed());
        change(
            &f,
            "UPDATE usage_records SET pricing_version='signed:fixture:2'",
        );
        assert_eq!(comparison(&f), agreed());
        change(&f, "UPDATE usage_records SET pricing_window_id=NULL");
        assert_eq!(comparison(&f), agreed());
    });
}

#[test]
fn r1491_unmatched_or_unpriced_response_prevents_partial_totals_and_conflicts_withdraw_the_reference()
 {
    runtime().block_on(async {
        let source=TestCatalog::new();
        let f=start().await;
        assert!(deliver_with_tier(&f, NEXT, split(3,4), Some("default")).await);
        bind(&f);
        log(&f,"one",FIRST);
        attach(&f,&source,1,"one");
        assert_eq!(comparison(&f),agreed());
        log(&f,"two",NEXT);
        assert_eq!(comparison(&f)["agree"],2);
        assert!(amount(&f).is_null());
        change(&f,"UPDATE usage_records SET
            (model,pricing_version,pricing_window_id)=
             (SELECT model,pricing_version,pricing_window_id FROM usage_records WHERE record_key='one')
             WHERE record_key='two'");
        assert_eq!(amount(&f),"1479");
        change(&f,"UPDATE usage_records SET reasoning_tokens=5 WHERE record_key='two'");
        assert_eq!(comparison(&f)["different"],1);
        assert!(amount(&f).is_null());
        change(&f,"UPDATE usage_records SET reasoning_tokens=4 WHERE record_key='two'");
        assert_eq!(amount(&f),"1479");
        attach(&f,&source,2,"two");
        assert_eq!(comparison(&f)["agree"],2);
        assert!(amount(&f).is_null());
    });
}

#[test]
fn r1491_auto_missing_or_unknown_lifetime_stays_unpriced_with_a_valid_catalog() {
    runtime().block_on(async {
        let source = TestCatalog::new();
        for (tier, details) in [
            (Some("auto"), split(3, 4)),
            (None, split(3, 4)),
            (
                Some("flex"),
                json!({"cached_tokens":10,"cache_write_tokens":7}),
            ),
        ] {
            let (f, _) = fixture_for(
                &std::env::current_exe().unwrap(),
                None,
                responses_tests::config(),
            )
            .await;
            assert!(deliver_with_tier(&f, FIRST, details, tier).await);
            bind(&f);
            log(&f, "one", FIRST);
            attach(&f, &source, 1, "one");
            assert_eq!(comparison(&f)["agree"], 1);
            assert!(amount(&f).is_null());
        }
    });
}

#[path = "response_budget_tests.rs"]
mod budget;
