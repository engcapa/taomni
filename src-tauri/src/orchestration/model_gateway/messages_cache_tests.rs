//! Real in-process response parsing, local effect recording and account
//! projection, without an external login or upstream network request.
use super::*;

async fn send_usage(f: &Fixture, id: &str, short: u32, long: u32) -> bool {
    let (send, mut output) = open(f).await;
    let start = frame(
        json!({"type":"message_start","message":{"id":id,"model":MODEL,"role":"assistant",
        "type":"message","content":[],"stop_reason":null,
        "usage":{"input_tokens":8,"cache_read_input_tokens":2,"cache_creation_input_tokens":3,"output_tokens":1,
            "cache_creation":{"ephemeral_5m_input_tokens":short,"ephemeral_1h_input_tokens":long}}}}),
    );
    let mut bytes = start.to_vec();
    bytes.extend_from_slice(&metered_end(5));
    bytes.extend_from_slice(&frame(json!({"type":"message_stop"})));
    send.send(Bytes::from(bytes)).await.unwrap();
    drop(send);
    while let Some(row) = output.next().await {
        if row.is_err() {
            return false;
        }
    }
    true
}

fn usage(f: &Fixture) -> Value {
    let view = account_page(f, "main").unwrap();
    assert!(!view.to_string().contains("private-msg"));
    assert_eq!(view["items"][0]["records"], 0);
    view["items"][0]["gatewayUsage"].clone()
}

#[test]
fn r1221_messages_aggregate_the_original_account_without_a_second_debit() {
    runtime().block_on(async {
        let f=fixture().await;
        let old=account_page(&f,"main").unwrap();
        assert!(send_usage(&f,"private-msg-1",3,0).await);
        assert_eq!(usage(&f)["messagesCache"],json!({"ttl5mTokens":3,"ttl1hTokens":0}));
        assert!(send_usage(&f,"private-msg-2",1,2).await);
        assert_eq!(usage(&f),json!({"requests":2,"measured":2,"inputTokens":26,"outputTokens":10,
            "cacheRead":4,"cacheWrite":6,"reasoning":null,"messagesCache":{"ttl5mTokens":4,"ttl1hTokens":2}}));
        let current=account_page(&f,"main").unwrap();
        for key in ["turnRef","scopes","heldScopes","records","maxHoldNano","settledNano","invoice","status"] {
            assert_eq!(old["items"][0][key],current["items"][0][key],"{key}");
        }
        assert!(account_page(&f,"detached").is_err());
        let s=f.owner.store_guard().unwrap();
        assert_eq!(s.conn.query_row("SELECT count(*) FROM usage_records",[],|r|r.get::<_,u32>(0)).unwrap(),0);
        assert!(s.conn.execute("UPDATE model_response_usage SET claude_writes_5m=0,claude_writes_1h=3",[]).is_err());
    });
}

#[test]
fn r1221_one_missing_split_keeps_the_total_but_hides_both_lifetime_counts() {
    runtime().block_on(async {
        for first in [true, false] {
            let f = fixture().await;
            if first {
                assert!(send_usage(&f, "private-msg-1", 1, 2).await);
            }
            assert!(deliver(&f, "private-msg-2", 5).await);
            if !first {
                assert!(send_usage(&f, "private-msg-1", 1, 2).await);
            }
            let row = usage(&f);
            assert_eq!(row["cacheWrite"], 6);
            assert!(row.get("messagesCache").is_none());
            assert!(row.get("responsesCache").is_none());
        }
    })
}

#[test]
fn r1221_malformed_split_or_failed_recording_does_not_partially_confirm_a_new_request() {
    runtime().block_on(async {
        for corrupt in [true, false] {
            let f = fixture().await;
            assert!(send_usage(&f, "private-msg-1", 2, 1).await);
            let prior = usage(&f);
            if !corrupt {
                f.owner.store_guard().unwrap().conn.execute_batch(
                    "CREATE TEMP TRIGGER reject_split BEFORE INSERT ON model_response_usage
                     WHEN NEW.claude_writes_1h IS NOT NULL BEGIN SELECT RAISE(ABORT,'denied'); END;"
                ).unwrap();
            }
            assert!(!send_usage(&f, "private-msg-2", 2, if corrupt { 2 } else { 1 }).await);
            assert_eq!(f.call("main", Value::Null).unwrap()["status"], "unknown");
            assert_eq!(observations(&f), 1);
            assert_eq!(usage(&f), prior);
        }
    })
}
