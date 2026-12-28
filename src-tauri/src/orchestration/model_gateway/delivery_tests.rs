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
    let (reg, rx) = review::request(f.state.clone(), prompt()).unwrap();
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
        sock.write_all(&first()).await.unwrap();
        wait.await.unwrap();
        if cancel {
            let mut byte = [0];
            assert!(matches!(sock.read(&mut byte).await, Ok(0) | Err(_)));
        } else {
            sock.write_all(&end()).await.unwrap();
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
    assert_eq!(
        f.call("main", Value::Null).unwrap()["status"],
        if cancel { "unknown" } else { "confirmed" }
    );
}
