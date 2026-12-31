//! In-process body, immutable measurements and the owner account page.
//! Deliberately no real provider request, sign-in or worker launch.
use super::*;

fn split(minutes: u32, hours: u32) -> Value {
    json!({"cached_tokens":10,"cache_write_tokens":minutes+hours,
        "cache_write_tokens_details":{"ttl_30m_tokens":minutes,"ttl_12h_tokens":hours}})
}

async fn deliver_response(f: &Fixture, id: &str, details: Value) -> bool {
    deliver_with_tier(f, id, details, None).await
}

async fn deliver_with_tier(f: &Fixture, id: &str, details: Value, tier: Option<&str>) -> bool {
    let (send, mut output) = open_projection(f, responses_tests::projected()).await;
    let mut events = responses_tests::events();
    events[0]["response"]["id"] = json!(id);
    events[2]["response"]["id"] = json!(id);
    events[2]["response"]["usage"] = json!({"input_tokens":100,"input_tokens_details":details,
        "output_tokens":11,"output_tokens_details":{"reasoning_tokens":4},"total_tokens":111});
    if let Some(tier) = tier {
        events[0]["response"]["service_tier"] = json!("priority");
        events[2]["response"]["service_tier"] = json!(tier);
    }
    let bytes: Vec<u8> = events.into_iter().flat_map(frame).collect();
    send.send(bytes.into()).await.unwrap();
    drop(send);
    while let Some(item) = output.next().await {
        if item.is_err() {
            return false;
        }
    }
    true
}

fn usage(f: &Fixture) -> Value {
    let page = account_page(f, "main").unwrap();
    assert_eq!(page["items"][0]["records"], 0);
    assert!(!page.to_string().contains("resp_private"));
    page["items"][0]["gatewayUsage"].clone()
}

#[test]
fn r981_response_cache_writes_are_bound_to_the_original_dispatch_and_never_counted_as_a_scanner_charge()
 {
    runtime().block_on(async{
        let (f,_)=fixture_for(&std::env::current_exe().unwrap(),None,responses_tests::config()).await;
        assert!(deliver_response(&f,"resp_private_a",split(30,7)).await);
        assert_eq!(usage(&f),json!({"requests":1,"measured":1,"inputTokens":100,"outputTokens":11,
            "cacheRead":10,"cacheWrite":null,"reasoning":4,
            "responsesCache":{"tokens":37,"ttl30mTokens":30,"ttl12hTokens":7}}));
        assert!(deliver_response(&f,"resp_private_b",split(0,4)).await);
        assert_eq!(observations(&f),2);
        assert_eq!(usage(&f),json!({"requests":2,"measured":2,"inputTokens":200,"outputTokens":22,
            "cacheRead":20,"cacheWrite":null,"reasoning":8,
            "responsesCache":{"tokens":41,"ttl30mTokens":30,"ttl12hTokens":11}}));
        assert!(account_page(&f,"side").is_err());
        let s=f.owner.store_guard().unwrap();
        for sql in [
            "UPDATE model_response_usage SET codex_writes_12h=0",
            "UPDATE model_response_usage SET codex_writes=codex_writes+1,codex_writes_30m=codex_writes_30m+1",
            "DELETE FROM model_response_usage",
            "INSERT OR REPLACE INTO model_response_usage SELECT * FROM model_response_usage LIMIT 1",
        ] {assert!(s.conn.execute_batch(sql).is_err(),"{sql}");}
    })
}

#[test]
fn r981_incomplete_responses_lifetimes_or_totals_do_not_publish_partial_measurements() {
    runtime().block_on(async {
        for include in [false, true] {
            let (f, _) = fixture_for(
                &std::env::current_exe().unwrap(),
                None,
                responses_tests::config(),
            )
            .await;
            assert!(deliver_response(&f, "resp_private_a", split(1, 2)).await);
            let mut second = json!({"cached_tokens":2});
            if include {
                second["cache_write_tokens"] = json!(6);
            }
            assert!(deliver_response(&f, "resp_private_b", second).await);
            let counts = usage(&f);
            assert_eq!(counts["inputTokens"], 200);
            assert_eq!(counts["cacheRead"], 12);
            assert!(counts["cacheWrite"].is_null());
            if include {
                assert_eq!(
                    counts["responsesCache"],
                    json!({"tokens":9,"ttl30mTokens":null,"ttl12hTokens":null})
                );
            } else {
                assert!(counts.get("responsesCache").is_none());
            }
        }
    })
}

#[test]
fn r981_failure_to_record_a_write_measurement_keeps_the_effect_unknown_and_the_previous_account_proof()
 {
    runtime().block_on(async{
        for corrupt in [false,true] {
            let (f,_)=fixture_for(&std::env::current_exe().unwrap(),None,responses_tests::config()).await;
            assert!(deliver_response(&f,"resp_private_first",split(4,5)).await);
            let original=usage(&f);
            let mut details=split(9,6);
            if corrupt { details["cache_write_tokens"]=json!(16); }
            else {
                f.owner.store_guard().unwrap().conn.execute_batch(
                    "CREATE TEMP TRIGGER deny_cache BEFORE INSERT ON model_response_usage WHEN NEW.codex_writes>0
                     BEGIN SELECT RAISE(ABORT,'stop'); END;").unwrap();
            }
            assert!(!deliver_response(&f,"resp_private_other",details).await);
            assert_eq!(f.call("main",Value::Null).unwrap()["status"],"unknown");
            assert_eq!(observations(&f),1);
            assert_eq!(usage(&f),original);
            assert!(review::request(f.state.clone(),responses_tests::projected()).is_err());
        }
    })
}

#[test]
fn r1451_only_the_final_tier_reaches_the_original_account_and_absent_reports_stay_absent() {
    runtime().block_on(async {
        let (f, _) = fixture_for(
            &std::env::current_exe().unwrap(),
            None,
            responses_tests::config(),
        )
        .await;
        assert!(deliver_with_tier(&f, "resp_private_tier", split(0, 3), Some("default")).await);
        let service =
            json!({"default":1,"flex":0,"scale":0,"priority":0,"fast":0,"ultrafast":0,"auto":0});
        assert_eq!(usage(&f)["responsesService"], service);
        assert!(deliver_response(&f, "resp_private_unspecified", split(4, 0)).await);
        let measured = usage(&f);
        assert_eq!(measured["requests"], 2);
        assert_eq!(measured["measured"], 2);
        assert_eq!(measured["responsesService"], service);
        assert_eq!(measured["responsesCache"]["tokens"], 7);
        assert_eq!(observations(&f), 2);
        assert!(account_page(&f, "side").is_err());
        let s = f.owner.store_guard().unwrap();
        let codes = s
            .conn
            .prepare("SELECT codex_service_tier FROM model_response_usage ORDER BY seq")
            .unwrap()
            .query_map([], |row| row.get::<_, Option<i32>>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(codes, vec![Some(1), None]);
    })
}

#[path = "response_log_tests.rs"]
mod log_checks;
