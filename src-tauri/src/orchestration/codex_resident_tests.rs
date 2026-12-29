//! Only local data structures and Tokio in-memory byte streams.
use super::*;
use tokio::io::AsyncReadExt;

const COMMAND: &str = "item/commandExecution/requestApproval";
const CHANGE: &str = "item/fileChange/requestApproval";

fn initial() -> SharedCodex {
    SharedCodex {
        connection: Connection::new(),
        thread_id: Some("thread".into()),
        active_turn_id: Some("turn".into()),
        pending_rpc: HashMap::new(),
        pending_permissions: HashMap::new(),
        liveness: LivenessState::Live,
        exit_code: None,
        source_seq: 0,
    }
}
fn params(call: &str) -> Value {
    json!({"threadId":"thread","turnId":"turn","itemId":call})
}

#[test]
fn r551_typed_ids_respond_only_to_the_original_item_and_once_per_connection() {
    let mut st = initial();
    let key = register(&mut st, 3, &json!(7), COMMAND, params("one")).unwrap();
    let other = register(&mut st, 3, &json!("7"), CHANGE, params("two")).unwrap();
    let req = st.pending_permissions.get(&key).unwrap().clone();
    assert!(current(&st, 3, &req));
    let encoded =
        |p: &PendingPermission, ok| serde_json::from_str::<Value>(&response(p, ok)).unwrap();
    assert_eq!(
        encoded(&req, true),
        json!({"jsonrpc":"2.0","id":7,"result":{"decision":"accept"}})
    );
    assert_eq!(
        encoded(&st.pending_permissions[&other], false),
        json!({"jsonrpc":"2.0","id":"7","result":{"decision":"decline"}})
    );
    assert!(register(&mut st, 3, &json!(7), CHANGE, params("another")).is_none());
    st.pending_permissions.remove(&key);
    assert!(!current(&st, 3, &req));
    assert!(register(&mut st, 3, &json!(7), COMMAND, params("one")).is_none());
    assert_eq!(st.pending_permissions.len(), 1);
    assert_ne!(st.connection.id, initial().connection.id);
}

#[test]
fn r551_network_roots_amendments_and_session_only_choices_cannot_inherit_one_time_consent() {
    let mut st = initial();
    for (field, extra) in [
        ("networkApprovalContext", json!({"host":"internal.invalid"})),
        ("additionalPermissions", json!({})),
        ("grantRoot", json!("/other")),
        ("proposedExecpolicyAmendment", json!(["program"])),
        ("proposedNetworkPolicyAmendments", json!([])),
        ("availableDecisions", json!(["acceptForSession", "decline"])),
        ("availableDecisions", json!(["accept", "cancel"])),
        ("availableDecisions", json!("accept")),
        ("turnId", json!("other")),
        ("threadId", json!("different")),
        ("callId", json!("other")),
        ("itemId", json!("")),
    ] {
        let mut input = params("item");
        input[field] = extra;
        assert!(
            register(&mut st, 1, &json!(1), COMMAND, input).is_none(),
            "{field}"
        );
    }
    assert!(
        register(
            &mut st,
            1,
            &json!(1),
            "item/tool/requestUserInput",
            params("item")
        )
        .is_none()
    );
    for raw in [
        Value::Null,
        json!(false),
        json!(""),
        json!(" x"),
        json!(1.25),
        json!({}),
        json!("x".repeat(513)),
    ] {
        assert!(register(&mut st, 1, &raw, CHANGE, params("item")).is_none());
    }
    assert!(st.pending_permissions.is_empty());
    let mut input = params("original");
    input["availableDecisions"] = json!(["accept", "acceptForSession", "decline", "cancel"]);
    assert!(register(&mut st, 1, &json!(1), COMMAND, input).is_some());
}

#[test]
fn r551_substituted_thread_turn_item_or_recycled_native_identity_invalidates_a_staged_decision() {
    for fault in [
        "thread",
        "turn",
        "item",
        "type",
        "input",
        "method",
        "liveness",
        "removed",
        "generation",
    ] {
        let mut st = initial();
        let key = register(&mut st, 2, &json!(12), COMMAND, params("a")).unwrap();
        let mut req = st.pending_permissions[&key].clone();
        let mut generation = 2;
        match fault {
            "thread" => st.thread_id = Some("different".into()),
            "turn" => st.active_turn_id = Some("other".into()),
            "item" => req.key.tool_call_id = Some("b".into()),
            "type" => req.raw_request_id = json!("12"),
            "input" => req.tool_input["reason"] = json!("different"),
            "method" => req.tool_name = CHANGE.into(),
            "removed" => st.pending_permissions.clear(),
            "generation" => generation += 1,
            _ => st.liveness = LivenessState::Unverifiable,
        }
        assert!(!current(&st, generation, &req), "{fault}");
    }
}

#[test]
fn r551_server_resolution_withdraws_only_the_matching_typed_request_and_not_a_later_turn() {
    let mut st = initial();
    let key = register(&mut st, 3, &json!(1), COMMAND, params("first")).unwrap();
    let other = register(&mut st, 3, &json!("1"), CHANGE, params("second")).unwrap();
    let shared = Arc::new(StdMutex::new(st));
    let (tx, mut rx) = broadcast::channel(4);
    let notify = |body| {
        notifications::handle_codex_notification(
            "serverRequest/resolved",
            &body,
            &shared,
            &tx,
            4,
            3,
        )
    };
    for body in [
        json!({"requestId":1}),
        json!({"threadId":"thread","requestId":2}),
        json!({"threadId":"other","requestId":1}),
        json!({"threadId":"thread","requestId":1,"turnId":"old"}),
    ] {
        notify(body);
    }
    assert!(rx.try_recv().is_err());
    notify(json!({"threadId":"thread","requestId":1}));
    let signal = rx.try_recv().unwrap();
    assert_eq!(signal.turn_ref.as_deref(), Some("turn"));
    assert_eq!(
        signal.event,
        AdapterEvent::CodexRequestCleared {
            request_id: "1".into(),
            item_id: "first".into()
        }
    );
    notify(json!({"threadId":"thread","requestId":1}));
    assert!(rx.try_recv().is_err());
    let st = shared.lock().unwrap();
    assert!(st.pending_permissions.contains_key(&other));
    assert!(!st.pending_permissions.contains_key(&key));
}

#[tokio::test]
async fn r551_closed_waiter_and_revocation_before_delimiter_never_flush_an_approval() {
    for stop_at in [0, 1, 2] {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let live = Arc::new(AtomicU64::new(0));
        let before = live.clone();
        let check: Guard = Box::new(move || before.fetch_add(1, Ordering::SeqCst) < stop_at);
        let writer =
            tokio::spawn(async move { send(&tx, r#"{"ok":true}"#.into(), Some(check)).await });
        let frame = rx.recv().await.unwrap();
        let (mut pipe, mut peer) = tokio::io::duplex(32);
        let result = frame.write(&mut pipe).await;
        drop(pipe);
        let mut raw = String::new();
        peer.read_to_string(&mut raw).await.unwrap();
        assert_eq!(result.is_ok(), stop_at == 2);
        assert_eq!(
            raw,
            match stop_at {
                0 => "",
                1 => r#"{"ok":true"#,
                _ => "{\"ok\":true}\n",
            }
        );
        assert_eq!(writer.await.unwrap().is_ok(), stop_at == 2);
    }
    let (tx, mut rx) = mpsc::unbounded_channel();
    let writer = tokio::spawn(async move { send(&tx, "{}".into(), Some(Box::new(|| true))).await });
    let frame = rx.recv().await.unwrap();
    writer.abort();
    let _ = writer.await;
    let (mut pipe, mut peer) = tokio::io::duplex(64);
    assert!(frame.write(&mut pipe).await.is_err());
    drop(pipe);
    let mut bytes = Vec::new();
    assert_eq!(peer.read_to_end(&mut bytes).await.unwrap(), 0);
}

#[tokio::test]
async fn r551_revoked_while_blocked_at_the_last_byte_leaves_no_parseable_message_at_eof() {
    let payload = r#"{"id":7,"result":{"decision":"accept"}}"#;
    let (mut pipe, mut peer) = tokio::io::duplex(payload.len() - 1);
    let live = AtomicBool::new(true);
    let check = || live.load(Ordering::Acquire);
    let mut bytes = vec![0; payload.len() - 1];
    {
        let write =
            crate::orchestration::actor_io::write_guarded_decision(&mut pipe, payload, &check);
        tokio::pin!(write);
        assert!(
            tokio::time::timeout(Duration::from_millis(30), &mut write)
                .await
                .is_err()
        );
        live.store(false, Ordering::Release);
        peer.read_exact(&mut bytes).await.unwrap();
        assert_eq!(
            write.await.unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
    }
    drop(pipe);
    peer.read_to_end(&mut bytes).await.unwrap();
    assert_eq!(bytes.len(), payload.len() - 1);
    assert!(serde_json::from_slice::<Value>(&bytes).is_err());
}
