//! Exercise the private account read with isolated effects, journal and
//! reservations. No process or connection to a provider is started.
use super::*;

#[test]
fn r2416_a_detached_log_for_this_response_blocks_the_estimate_without_moving_the_hold() {
    runtime().block_on(async {
        let catalog = TestCatalog::new();
        let f = held(&catalog).await;
        stop(&f);
        let held = positions(&f, "unknown", None);
        log(&f, "detached", NEXT);
        change(&f, "UPDATE usage_records SET dispatch_id=NULL");
        // Same turn but a different response.
        assert_eq!(estimate(&f)["referenceNanoUsd"], "1311");
        change(
            &f,
            "UPDATE usage_records SET request_id='resp_private_original',account_scope='other'",
        );
        assert_eq!(estimate(&f)["referenceNanoUsd"], "1311");
        change(
            &f,
            "UPDATE usage_records SET account_scope='review',session_id='other'",
        );
        assert_eq!(estimate(&f)["referenceNanoUsd"], "1311");
        change(
            &f,
            "UPDATE usage_records SET session_id='thread-a',provider_instance='other'",
        );
        assert_eq!(estimate(&f)["referenceNanoUsd"], "1311");
        change(&f, "UPDATE usage_records SET provider_instance='codex'");
        for owner in [None, Some("another-dispatch")] {
            if owner.is_some() {
                change(
                    &f,
                    "UPDATE usage_records SET dispatch_id='another-dispatch'",
                );
            }
            refresh(&f);
            let view = row(&f);
            assert_eq!(view["gatewayUsage"]["requests"], 1);
            assert_eq!(view["gatewayUsage"]["inputTokens"], 100);
            assert!(view["gatewayUsage"].get("responsesEstimate").is_none());
            assert!(view["gatewayUsage"].get("responsesComparison").is_none());
            assert!(view["invoice"].is_null());
            assert_eq!(view["records"], 0);
            assert_eq!(positions(&f, "unknown", None), held);
            let current: Option<String> = f
                .owner
                .store_guard()
                .unwrap()
                .conn
                .query_row(
                    "SELECT dispatch_id FROM usage_records WHERE record_key='detached'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(current.as_deref(), owner);
        }
    });
}

fn reserve(f: &Fixture, turn: &str) {
    f.owner
        .commit(|s| {
            s.reserve_budget_turn(
                &format!("run:{}", f.state.run),
                &f.state.dispatch,
                turn,
                Some(1),
                false,
                now_ms(),
            )?;
            Ok(())
        })
        .unwrap();
}

// The durable table admits both channel counts independently. Insert
// through its original foreign keys and immutable effect/pin guards.
fn second_response(f: &Fixture, epoch: i64, input: u32) {
    change(f, "INSERT INTO effects(operation_id,run_id,task_id,dispatch_id,request_id,kind,
          target_ref,state,created_at,updated_at)
          SELECT 'second-response',run_id,task_id,dispatch_id,'second',kind,target_ref,state,created_at,updated_at
          FROM effects WHERE kind='model.request'");
    let reference = contract::digest(
        json!(["taomni.model.usage.v1", "codex", NEXT])
            .to_string()
            .as_bytes(),
    );
    let inserted = f.owner.store_guard().unwrap().conn.execute(
        "INSERT INTO model_response_usage(operation_id,dispatch_id,epoch,profile_generation,provider,
            response_ref,input_tokens,output_tokens,cache_read,reasoning,codex_writes,codex_writes_30m,
            codex_writes_12h,codex_service_tier,codex_pricing_window_id)
         SELECT 'second-response',dispatch_id,?1,profile_generation,provider,?2,?3,output_tokens,
            cache_read,reasoning,codex_writes,codex_writes_30m,codex_writes_12h,codex_service_tier,
            codex_pricing_window_id FROM model_response_usage",
        params![epoch,reference,input]
    ).unwrap();
    assert_eq!(inserted, 1);
}

#[test]
fn r2417_a_detached_request_blocks_only_its_original_turn_on_a_shared_session() {
    runtime().block_on(async {
        let catalog = TestCatalog::new();
        let f = held(&catalog).await;
        reserve(&f, "resume-2");
        change(&f,"UPDATE dispatches SET epoch=2");
        change(&f,"INSERT INTO dispatch_billing_pins(dispatch_id,epoch,profile_generation,identity_json,verified_at_ms)
            SELECT dispatch_id,2,profile_generation,identity_json,verified_at_ms FROM dispatch_billing_pins WHERE epoch=1");
        second_response(&f,2,100);
        let read = || {
            let page = account_page(&f,"main").unwrap();
            assert_eq!(page["total"],2);
            assert!(!page.to_string().contains("resp_private"));
            // Sorted by turn ID: resume-2, then turn-1.
            std::array::from_fn::<_,2,_>(|i| page["items"][i]["gatewayUsage"]["responsesEstimate"]["referenceNanoUsd"].clone())
        };
        assert_eq!(read(),[json!("1311"),json!("1311")]);
        log(&f,"late",NEXT);
        change(&f,"UPDATE usage_records SET dispatch_id=NULL");
        assert_eq!(read(),[Value::Null,json!("1311")]);
        change(&f,"UPDATE usage_records SET request_id='resp_private_original'");
        assert_eq!(read(),[json!("1311"),Value::Null]);
    });
}

#[test]
fn r2418_request_only_change_retires_the_unlogged_page_cursor() {
    runtime().block_on(async {
        let catalog = TestCatalog::new();
        let f = held(&catalog).await;
        for number in 2..=9 {
            reserve(&f, &format!("turn-{number}"));
        }
        log(&f, "late", NEXT);
        change(&f, "UPDATE usage_records SET dispatch_id=NULL");
        let page = account_page(&f, "main").unwrap();
        assert_eq!(page["next"]["offset"], 8);
        assert_eq!(
            page["items"][0]["gatewayUsage"]["responsesEstimate"]["referenceNanoUsd"],
            "1311"
        );
        let next = || {
            accounts::execute(
                &f.owner,
                "main",
                f.state.epoch,
                serde_json::from_value(json!({"generation":"g","provider":"codex","evidence":{
                    "slotRef":page["slotRef"],"review":page["review"],"cursor":page["next"]
                }}))
                .unwrap(),
            )
        };
        change(
            &f,
            "UPDATE usage_records SET request_id='another-unmatched-request'",
        );
        assert_eq!(next().unwrap()["offset"], 8);
        // No timestamp, amount, pin, reservation or login has changed.
        change(
            &f,
            "UPDATE usage_records SET request_id='resp_private_original'",
        );
        assert_eq!(next().unwrap_err().message_key, "orch.error.previewStale");
        let fresh = account_page(&f, "main").unwrap();
        assert_ne!(fresh["next"], page["next"]);
        assert!(
            fresh["items"][0]["gatewayUsage"]
                .get("responsesEstimate")
                .is_none()
        );
    });
}

#[test]
fn r2419_a_second_response_cannot_borrow_the_first_requests_spare_u32_capacity() {
    runtime().block_on(async {
        let catalog = TestCatalog::new();
        for excess in [0, 1] {
            let f = held(&catalog).await;
            let before = positions(&f, "reserved", None);
            // This response has eleven output tokens. The combined total
            // across both responses fits two u32 values in both cases.
            second_response(&f, 1, u32::MAX - 11 + excess);
            assert_eq!(account_page(&f, "main").is_ok(), excess == 0);
            assert_eq!(positions(&f, "reserved", None), before);
        }
    });
}
