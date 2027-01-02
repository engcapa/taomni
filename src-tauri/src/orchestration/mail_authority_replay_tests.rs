//! Ordinary task mail, independent of the additional handoff proof checks.
use super::*;
use serde_json::{Value, json};

fn leased() -> (OrchestrationStore, Value) {
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    store.conn.execute_batch(
        "INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
         VALUES ('run','p','main','goal','owner','Codex','v1','active',1);
         INSERT INTO mailboxes(id,run_id,address_kind,owner_id,next_seq) VALUES ('box','run','direct','box',2);
         INSERT INTO messages(id,run_id,sender_principal,message_type,payload_ref,created_at)
         VALUES ('m1','run','sender','directive','first',1),('m2','run','sender','directive','second',2);
         INSERT INTO deliveries(id,mailbox_id,message_id,mailbox_seq,attempt,lease_until,created_at)
         VALUES ('d1','box','m1',1,1,1000,1),('d2','box','m2',2,2,1000,2);"
    ).unwrap();
    let receipt = json!({"deliveries":[
        {"deliveryId":"d1","messageId":"m1","mailboxSeq":1,"messageType":"directive",
         "senderPrincipal":"sender","payload":"first","consumerGeneration":1,"redelivered":false},
        {"deliveryId":"d2","messageId":"m2","mailboxSeq":2,"messageType":"directive",
         "senderPrincipal":"sender","payload":"second","consumerGeneration":1,"redelivered":true}
    ]});
    assert!(verify_cached_inbox(&store, "run", "box", &receipt).is_ok());
    (store, receipt)
}

#[test]
fn r2751_replaying_known_ids_does_not_authenticate_a_different_message() {
    let (store, receipt) = leased();
    for (key, value) in [
        ("payload", json!("other body")),
        ("messageType", json!("other")),
        ("senderPrincipal", json!("other")),
        ("consumerGeneration", json!(2)),
        ("redelivered", json!(false)),
        ("mailboxSeq", json!(1)),
        ("expired", json!(true)),
        ("extra", json!("unexpected")),
    ] {
        let mut altered = receipt.clone();
        altered["deliveries"][1][key] = value;
        assert!(
            verify_cached_inbox(&store, "run", "box", &altered).is_err(),
            "{key}"
        );
    }
}

#[test]
fn r2752_the_original_consumer_and_delivery_record_must_still_agree() {
    for sql in [
        "UPDATE mailboxes SET consumer_generation=2",
        "UPDATE deliveries SET consumer_generation=2 WHERE id='d2'",
        "UPDATE deliveries SET attempt=0 WHERE id='d1'",
        "UPDATE deliveries SET attempt=2 WHERE id='d1'",
        "UPDATE messages SET sender_principal='changed' WHERE id='m2'",
        "UPDATE messages SET payload_ref='changed' WHERE id='m1'",
    ] {
        let (store, receipt) = leased();
        store.conn.execute_batch(sql).unwrap();
        assert!(
            verify_cached_inbox(&store, "run", "box", &receipt).is_err(),
            "{sql}"
        );
    }
}

#[test]
fn r2753_redaction_never_releases_the_previously_acknowledged_body() {
    let (store, mut receipt) = leased();
    store
        .conn
        .execute_batch("UPDATE deliveries SET acked_at=100 WHERE id='d1'")
        .unwrap();
    assert!(verify_cached_inbox(&store, "run", "box", &receipt).is_ok());
    store
        .conn
        .execute_batch("UPDATE messages SET payload_ref='' WHERE id='m1'")
        .unwrap();
    assert!(verify_cached_inbox(&store, "run", "box", &receipt).is_err());
    receipt["deliveries"][0]["payload"] = json!("");
    receipt["deliveries"][0]["expired"] = json!(true);
    assert!(verify_cached_inbox(&store, "run", "box", &receipt).is_ok());
    receipt["deliveries"][0]["payload"] = json!("first");
    assert!(verify_cached_inbox(&store, "run", "box", &receipt).is_err());
}

#[test]
fn r2754_a_cached_batch_cannot_repeat_or_reorder_deliveries() {
    let (store, receipt) = leased();
    for i in 0..3 {
        let mut changed = receipt.clone();
        match i {
            0 => changed["deliveries"].as_array_mut().unwrap().reverse(),
            1 => changed["deliveries"][1] = receipt["deliveries"][0].clone(),
            _ => changed["private"] = json!("unexpected"),
        }
        assert!(verify_cached_inbox(&store, "run", "box", &changed).is_err());
    }
}
