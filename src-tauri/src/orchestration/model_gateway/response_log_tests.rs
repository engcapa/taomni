//! The log is never an authority. Use a verified account and a real
//! in-process gateway measurement. Compare only its own confirmed records.
use super::*;
use rusqlite::params;

const FIRST: &str = "resp_private_original";
const NEXT: &str = "resp_private_second";

async fn start() -> Fixture {
    let (f, _) = fixture_for(
        &std::env::current_exe().unwrap(),
        None,
        responses_tests::config(),
    )
    .await;
    assert!(deliver_with_tier(&f, FIRST, split(3, 4), Some("flex")).await);
    f
}

fn bind(f: &Fixture) {
    let dispatch = &f.state.dispatch;
    f.owner
        .commit(|s| {
            let now = now_ms();
            let provider = f.state.manifest.provider();
            let login =
                accounts::login_for(s, f.root.path(), provider, Some(dispatch), now)?.unwrap();
            s.bind_billing_identity(dispatch, provider, "thread-a", Some(&login.identity), now)?;
            s.conn
                .execute(
                    "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,
               native_session_ref,workspace_identity,updated_at)
             VALUES('consumer',?1,'codex','fixture','review','thread-a','worktree',?2)",
                    params![dispatch, now],
                )
                .unwrap();
            s.record_reservation_request_link(
                dispatch,
                "turn-1",
                Some("turn-1"),
                Some("native-a"),
                Some(FIRST),
                now,
            )?;
            Ok(())
        })
        .unwrap();
}

fn log(f: &Fixture, key: &str, request: &str) {
    let s = f.owner.store_guard().unwrap();
    s.conn
        .execute(
            "INSERT INTO usage_records(record_key,source_kind,provider_instance,
           account_scope,model,session_id,turn_id,request_id,dispatch_id,usage_quality,
           input_tokens,cache_read_tokens,cache_write_5m_tokens,cache_write_basis,
           output_tokens,reasoning_tokens,price_quality,observed_at_ms,updated_at_ms)
         VALUES(?1,'codex_jsonl','codex','review','sample','thread-a','native-a',?2,
            ?3,'confirmed',83,10,7,'total',11,4,'unknown',?4,?4)",
            params![key, request, f.state.dispatch, now_ms()],
        )
        .unwrap();
}

fn change(f: &Fixture, sql: &str) {
    assert_eq!(
        f.owner
            .store_guard()
            .unwrap()
            .conn
            .execute(sql, [])
            .unwrap(),
        1
    );
}

fn row(f: &Fixture) -> Value {
    let page = account_page(f, "main").unwrap();
    for private in ["resp_private", "thread-a", "native-a", &f.state.dispatch] {
        assert!(!page.to_string().contains(private));
    }
    assert_eq!(page["total"], 1);
    page["items"][0].clone()
}

fn comparison(f: &Fixture) -> Value {
    row(f)["gatewayUsage"]["responsesComparison"].clone()
}

fn agreed() -> Value {
    json!({"agree":1,"different":0,"partial":0,
        "service":{"default":0,"flex":1,"scale":0,"priority":0,"fast":0,"ultrafast":0,"auto":0}})
}

#[test]
fn r1481_same_response_compares_all_channels_without_counting_an_extra_hold_or_invoice() {
    runtime().block_on(async {
        let f = start().await;
        bind(&f);
        let before = row(&f);
        assert_eq!(before["records"], 0);
        assert!(before["gatewayUsage"].get("responsesComparison").is_none());
        log(&f, "one", FIRST);
        let after = row(&f);
        assert_eq!(after["records"], 1);
        assert_eq!(after["gatewayUsage"]["responsesComparison"], agreed());
        for key in [
            "turnRef",
            "scopes",
            "maxHoldNano",
            "settledNano",
            "status",
            "invoice",
        ] {
            assert_eq!(after[key], before[key]);
        }
        assert_eq!(after["gatewayUsage"]["requests"], 1);
        assert_eq!(after["gatewayUsage"]["inputTokens"], 100);
        assert_eq!(observations(&f), 1);
        assert!(account_page(&f, "side").is_err());
    })
}

#[test]
fn r1481_equal_totals_cannot_hide_cache_or_reasoning_disagreement() {
    runtime().block_on(async {
        let f = start().await;
        bind(&f);
        log(&f, "one", FIRST);
        for values in [
            "input_tokens=82,cache_read_tokens=11",
            "input_tokens=83,cache_read_tokens=11,cache_write_5m_tokens=6",
            "input_tokens=83,cache_read_tokens=10,cache_write_5m_tokens=7,reasoning_tokens=5",
            "reasoning_tokens=4,output_tokens=10",
            "output_tokens=11,input_tokens=84",
        ] {
            change(
                &f,
                &format!("UPDATE usage_records SET {values} WHERE record_key='one'"),
            );
            assert_eq!(comparison(&f), json!({"agree":0,"different":1,"partial":0}));
        }
        change(
            &f,
            "UPDATE usage_records SET input_tokens=83 WHERE record_key='one'",
        );
        assert_eq!(comparison(&f), agreed());
    })
}

#[test]
fn r1481_matching_totals_alone_do_not_assign_a_tier_and_an_unlabelled_response_stays_unknown() {
    runtime().block_on(async {
        let f = start().await;
        assert!(deliver_response(&f, NEXT, split(3, 4)).await);
        bind(&f);
        log(&f, "one", "resp_private_unrelated");
        assert!(comparison(&f).is_null());
        log(&f, "two", NEXT);
        assert_eq!(comparison(&f), json!({"agree":1,"different":0,"partial":0}));
        log(&f, "three", FIRST);
        let mut both = agreed();
        both["agree"] = json!(2);
        assert_eq!(comparison(&f), both);
        assert_eq!(row(&f)["records"], 3);
    })
}

#[test]
fn r1481_a_duplicate_request_never_selects_the_one_copy_with_the_desired_counters() {
    runtime().block_on(async {
        let f = start().await;
        bind(&f);
        log(&f,"one",FIRST);
        log(&f,"copy",FIRST);
        assert!(comparison(&f).is_null());
        change(&f,"UPDATE usage_records SET input_tokens=9,account_scope='different' WHERE record_key='copy'");
        let page = row(&f);
        assert_eq!(page["records"],1);
        assert_eq!(page["unassignedOnDispatch"],true);
        assert!(page["gatewayUsage"].get("responsesComparison").is_none());
        change(&f,"DELETE FROM usage_records WHERE record_key='copy'");
        assert_eq!(comparison(&f),agreed());
    })
}

#[test]
fn r1481_unbound_unconfirmed_relabelled_and_ambiguous_observations_stay_separate() {
    runtime().block_on(async {
        let f = start().await;
        log(&f, "one", FIRST);
        assert!(comparison(&f).is_null());
        bind(&f);
        assert_eq!(comparison(&f), agreed());
        for values in [
            "usage_quality='snapshot'",
            "usage_quality='confirmed',source_kind='realtime_provisional'",
            "source_kind='codex_jsonl',cache_write_basis='conflict'",
            "cache_write_basis='total',session_id='elsewhere'",
            "session_id='thread-a',account_scope='another'",
            "account_scope='review',category='advisor'",
            "category='primary',dispatch_id=NULL",
        ] {
            change(
                &f,
                &format!("UPDATE usage_records SET {values} WHERE record_key='one'"),
            );
            assert!(comparison(&f).is_null(), "{values}");
        }
    })
}

#[test]
fn r1481_unknown_gateway_write_count_does_not_masquerade_as_a_zero_measurement() {
    runtime().block_on(async {
        let f = start().await;
        assert!(deliver_with_tier(&f, NEXT, json!({"cached_tokens":10}), Some("auto")).await);
        bind(&f);
        log(&f, "two", NEXT);
        assert_eq!(comparison(&f), json!({"agree":0,"different":0,"partial":1}));
        change(
            &f,
            "UPDATE usage_records SET output_tokens=12 WHERE record_key='two'",
        );
        assert_eq!(comparison(&f), json!({"agree":0,"different":1,"partial":0}));
        change(
            &f,
            "UPDATE usage_records SET reasoning_tokens=13 WHERE record_key='two'",
        );
        assert!(account_page(&f, "main").is_err());
    })
}

#[path = "response_reference_tests.rs"]
mod reference;
