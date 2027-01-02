//! Exercise an in-process body stream, real leases and SQLite effects.
//! No child process, network connection or genuine provider is involved.
use super::*;
use axum::body::Bytes;
use futures::StreamExt;
use tokio::sync::mpsc;

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .on_thread_start(install_test_authority)
        .build()
        .unwrap()
}

fn frame(value: Value) -> Bytes {
    Bytes::from(format!("data: {value}\n\n"))
}
fn first() -> Bytes {
    frame(
        json!({"type":"message_start","message":{"id":"m","model":MODEL,
        "role":"assistant","type":"message","stop_reason":null,"content":[]}}),
    )
}
fn end() -> Bytes {
    frame(json!({"type":"message_delta","delta":{"stop_reason":"end_turn"}}))
}

async fn open(f: &Fixture) -> (mpsc::Sender<Bytes>, axum::body::BodyDataStream) {
    open_projection(f, prompt()).await
}

async fn open_projection(
    f: &Fixture,
    projection: contract::Projection,
) -> (mpsc::Sender<Bytes>, axum::body::BodyDataStream) {
    let (reg, rx) = review::request(f.state.clone(), projection).unwrap();
    let view = f.call("main", Value::Null).unwrap();
    assert_eq!(view["responseStream"], true);
    assert_eq!(view["verifiedBytes"], 0);
    f.call("main", f.approve(&view)).unwrap();
    let permit = Arc::new(rx.await.unwrap());
    let receipt = access::Receipt::issue(&reg.challenge, &permit).unwrap();
    let (send, mut receive) = mpsc::channel(1);
    let stream =
        async_stream::stream! {while let Some(bytes)=receive.recv().await{yield Ok(bytes);}};
    let body = streamed::outgoing(reg, permit, receipt, stream).unwrap();
    (send, body.into_data_stream())
}

#[test]
fn r166_stream_publishes_verified_progress_and_finishes_only_after_clean_eof() {
    runtime().block_on(async {
        let f = fixture().await;
        let (send, mut output) = open(&f).await;
        send.send(first()).await.unwrap();
        let chunk = output.next().await.unwrap().unwrap();
        assert!(
            std::str::from_utf8(&chunk)
                .unwrap()
                .contains("message_start")
        );
        let progress = f.call("main", Value::Null).unwrap();
        assert_eq!(progress["status"], "sending");
        assert_eq!(progress["verifiedBytes"], chunk.len());
        assert!(progress.get("body").is_none());
        send.send(end()).await.unwrap();
        send.send(frame(json!({"type":"message_stop"})))
            .await
            .unwrap();
        let status: String = f
            .owner
            .store_guard()
            .unwrap()
            .conn
            .query_row(
                "SELECT state FROM effects WHERE kind='model.request'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(status, "dispatched");
        drop(send);
        let terminal = output.next().await.unwrap().unwrap();
        assert!(
            std::str::from_utf8(&terminal)
                .unwrap()
                .contains("message_stop")
        );
        assert!(output.next().await.is_none());
        assert_eq!(f.call("main", Value::Null).unwrap()["status"], "confirmed");
    });
}

#[test]
fn r166_disconnect_or_truncated_stream_retains_unknown_effect_without_replay() {
    runtime().block_on(async {
        for cancel in [false, true] {
            let f = fixture().await;
            let (send, mut output) = open(&f).await;
            send.send(first()).await.unwrap();
            assert!(output.next().await.unwrap().is_ok());
            if cancel {
                drop(output);
                tokio::time::timeout(Duration::from_secs(3), send.closed())
                    .await
                    .unwrap();
            } else {
                send.send(end()).await.unwrap();
                drop(send);
                assert!(output.next().await.unwrap().is_err());
                drop(output);
            }
            assert_eq!(f.call("main", Value::Null).unwrap()["status"], "unknown");
            assert!(review::request(f.state.clone(), prompt()).is_err());
        }
    });
}

#[test]
#[ignore = "Hosted Linux loopback only, disposable broker scope"]
fn orchestration_native_provisional_stream_delivery_and_revocation() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    runtime().block_on(async {
        tokio::time::timeout(Duration::from_secs(20), async {
            for cancel in [false, true] {
                wire_delivery(cancel).await;
            }
        })
        .await
        .unwrap()
    });
}

async fn wire_delivery(cancel: bool) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let f = fixture().await;
    let (reg, rx) = review::request(f.state.clone(), prompt()).unwrap();
    let view = f.call("main", Value::Null).unwrap();
    f.call("main", f.approve(&view)).unwrap();
    let permit = Arc::new(rx.await.unwrap());
    let receipt = access::Receipt::issue(&reg.challenge, &permit).unwrap();
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let (ok, wait) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut req = Vec::new();
        while !req.ends_with(b"\r\n\r\n") {
            assert!(req.len() < 4096);
            req.push(sock.read_u8().await.unwrap());
        }
        let request = std::str::from_utf8(&req).unwrap().to_lowercase();
        assert!(!request.contains("authorization") && !request.contains("api-key"));
        sock.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
        )
        .await
        .unwrap();
        sock.write_all(&metered_start("local-reply")).await.unwrap();
        wait.await.unwrap();
        if cancel {
            let mut byte = [0];
            assert!(matches!(sock.read(&mut byte).await, Ok(0) | Err(_)));
        } else {
            sock.write_all(&metered_end(32)).await.unwrap();
            sock.write_all(&frame(json!({"type":"message_stop"})))
                .await
                .unwrap();
            sock.shutdown().await.unwrap();
        }
    });
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let source = client.get(format!("http://{addr}/")).send().await.unwrap();
    let body = streamed::outgoing(reg, permit, receipt, source.bytes_stream()).unwrap();
    let mut data = body.into_data_stream();
    let first = data.next().await.unwrap().unwrap();
    assert!(
        std::str::from_utf8(&first)
            .unwrap()
            .contains("message_start")
    );
    assert_eq!(
        f.call("main", Value::Null).unwrap()["verifiedBytes"],
        first.len()
    );
    // The peer is still waiting for proof that the first event was observed.
    if cancel {
        let reply = f
            .call(
                "main",
                json!({"operationId":view["operationId"],"review":view["review"],"allow":false}),
            )
            .unwrap();
        assert_eq!(reply["status"], "cancelRequested");
    }
    ok.send(()).unwrap();
    let next = data.next().await.unwrap();
    if cancel {
        assert!(next.is_err());
    } else {
        assert!(
            std::str::from_utf8(&next.unwrap())
                .unwrap()
                .contains("message_stop")
        );
    }
    assert!(data.next().await.is_none());
    server.await.unwrap();
    assert_eq!(observations(&f), if cancel { 0 } else { 1 });
    assert_eq!(
        f.call("main", Value::Null).unwrap()["status"],
        if cancel { "unknown" } else { "confirmed" }
    );
}

fn metered_start(id: &str) -> Bytes {
    frame(
        json!({"type":"message_start","message":{"id":id,"model":MODEL,"role":"assistant",
        "type":"message","content":[],"stop_reason":null,
        "usage":{"input_tokens":8,"cache_read_input_tokens":2,"cache_creation_input_tokens":3,"output_tokens":1}}}),
    )
}

fn metered_end(output: u32) -> Bytes {
    frame(
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":output}}),
    )
}

pub(super) fn account_page(f: &Fixture, window: &str) -> Result<Value> {
    let call = |value: Value| {
        accounts::execute(
            &f.owner,
            window,
            f.state.epoch,
            serde_json::from_value(value).unwrap(),
        )
    };
    let mut req = json!({"generation":"g","provider":f.state.manifest.provider()});
    let catalog = call(req.clone())?;
    req["evidence"] = json!({"slotRef":catalog["items"][0]["slotRef"],"review":catalog["review"]});
    call(req)
}

fn observations(f: &Fixture) -> u32 {
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .query_row("SELECT count(*) FROM model_response_usage", [], |r| {
            r.get(0)
        })
        .unwrap()
}

async fn deliver(f: &Fixture, id: &str, output: u32) -> bool {
    let (send, mut body) = open(f).await;
    send.send(metered_start(id)).await.unwrap();
    assert!(body.next().await.unwrap().is_ok());
    send.send(metered_end(output)).await.unwrap();
    send.send(frame(json!({"type":"message_stop"})))
        .await
        .unwrap();
    drop(send);
    let final_frame = body.next().await.unwrap();
    assert!(body.next().await.is_none());
    final_frame.is_ok()
}

#[test]
fn r406_project_the_original_account_once_without_creating_a_scanner_charge() {
    runtime().block_on(async{
        let f=fixture().await;
        let prior=account_page(&f,"main").unwrap();
        assert_eq!(prior["total"],1);
        assert!(prior["items"][0].get("gatewayUsage").is_none());
        assert!(deliver(&f,"private-response-one",10).await);
        assert!(deliver(&f,"private-response-two",5).await);
        let page=account_page(&f,"main").unwrap();
        let row=&page["items"][0];
        assert_eq!(row["gatewayUsage"],json!({"requests":2,"measured":2,"inputTokens":26,"outputTokens":15,
            "cacheRead":4,"cacheWrite":6,"reasoning":null}));
        for field in ["records","scopes","heldScopes","settledNano","maxHoldNano","turnRef","status","invoice"]{
            assert_eq!(row[field],prior["items"][0][field],"{field}");
        }
        assert_eq!(observations(&f),2);
        assert!(!page.to_string().contains("private-response"));
        assert!(account_page(&f,"detached").is_err());
        let store=f.owner.store_guard().unwrap();
        let count:u32=store.conn.query_row("SELECT count(*) FROM usage_records",[],|r|r.get(0)).unwrap();
        assert_eq!(count,0);
        for sql in ["UPDATE model_response_usage SET input_tokens=1","DELETE FROM model_response_usage",
            "INSERT OR REPLACE INTO model_response_usage SELECT * FROM model_response_usage LIMIT 1"]{
            assert!(store.conn.execute(sql,[]).is_err());
        }
        assert_eq!(store.conn.execute("UPDATE effects SET state='unknown' WHERE operation_id IN
            (SELECT operation_id FROM model_response_usage LIMIT 1)",[]).unwrap(),1);
        drop(store);
        assert!(account_page(&f,"main").is_err());
    });
}

#[test]
fn r406_duplicate_response_or_excess_output_prevents_confirmation_without_losing_prior_evidence() {
    runtime().block_on(async {
        for extra in [false, true] {
            let f = fixture().await;
            assert!(deliver(&f, "same-answer", 2).await);
            let good = account_page(&f, "main").unwrap();
            if extra {
                assert!(!deliver(&f, "other-answer", 129).await);
            } else {
                assert!(!deliver(&f, "same-answer", 2).await);
            }
            assert_eq!(f.call("main", Value::Null).unwrap()["status"], "unknown");
            assert_eq!(observations(&f), 1);
            assert_eq!(account_page(&f, "main").unwrap(), good);
            assert!(review::request(f.state.clone(), prompt()).is_err());
        }
    });
}

#[test]
fn r406_incomplete_provider_reporting_marks_missing_counts_without_publishing_a_partial_total() {
    runtime().block_on(async{
        let f=fixture().await;
        assert!(deliver(&f,"measured",3).await);
        let (send,mut output)=open(&f).await;
        send.send(first()).await.unwrap();
        assert!(output.next().await.unwrap().is_ok());
        send.send(end()).await.unwrap();
        send.send(frame(json!({"type":"message_stop"}))).await.unwrap();
        assert_eq!(observations(&f),1);
        drop(send);
        assert!(output.next().await.unwrap().is_ok());
        assert!(output.next().await.is_none());
        assert_eq!(account_page(&f,"main").unwrap()["items"][0]["gatewayUsage"],
            json!({"requests":2,"measured":1,"inputTokens":null,"outputTokens":null,"cacheRead":null,"cacheWrite":null,"reasoning":null}));
    });
}

#[test]
fn r406_responses_finish_the_same_gateway_proof_without_adding_reasoning_twice() {
    runtime().block_on(async{
        let (f,_)=fixture_for(&std::env::current_exe().unwrap(),None,responses_tests::config()).await;
        let (send,mut output)=open_projection(&f,responses_tests::projected()).await;
        let mut events=responses_tests::events();
        events[2]["response"]["usage"]=json!({"input_tokens":100,"input_tokens_details":{"cached_tokens":8},
            "output_tokens":17,"output_tokens_details":{"reasoning_tokens":12},"total_tokens":117});
        let bytes:Vec<u8>=events.into_iter().flat_map(frame).collect();
        send.send(bytes.into()).await.unwrap();
        drop(send);
        while let Some(item)=output.next().await{item.unwrap();}
        assert_eq!(f.call("main",Value::Null).unwrap()["status"],"confirmed");
        assert_eq!(observations(&f),1);
        let page=account_page(&f,"main").unwrap();
        assert_eq!(page["items"][0]["gatewayUsage"],json!({"requests":1,"measured":1,
            "inputTokens":100,"outputTokens":17,"cacheRead":8,"cacheWrite":null,"reasoning":12}));
        assert_eq!(page["items"][0]["records"],0);
    });
}

#[path = "messages_cache_tests.rs"]
mod creation;
#[path = "responses_cache_tests.rs"]
mod writes;

#[path = "signed_cap_hold_tests.rs"]
mod signed_cap_hold_tests;
