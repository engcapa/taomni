//! Only in-memory frames and Tokio's bounded duplex buffer are used here.
use super::*;
use tokio::io::AsyncReadExt;

struct Frames {
    state: Arc<StdMutex<SharedState>>,
    events: broadcast::Sender<AdapterEventEnvelope>,
    received: broadcast::Receiver<AdapterEventEnvelope>,
    controls: mpsc::UnboundedSender<WriterFrame>,
    replies: mpsc::UnboundedReceiver<WriterFrame>,
}

impl Frames {
    fn new() -> Self {
        let mut state = SharedState::new();
        state.session_id = Some("s".into());
        state.start_prompt("turn-1".into(), "read this\n一");
        let (events, received) = broadcast::channel(16);
        let (controls, replies) = mpsc::unbounded_channel();
        Self {
            state: Arc::new(StdMutex::new(state)),
            events,
            received,
            controls,
            replies,
        }
    }
    fn frame(&self, frame: Value) {
        handle_stdout_frame(
            &frame,
            3,
            4,
            None,
            &self.state,
            &self.events,
            &self.controls,
        );
    }
    fn replay(&mut self) {
        self.frame(json!({"type":"user","session_id":"s","isReplay":true,
            "message":{"role":"user","content":[{"type":"text","text":"read this\n一"}]}}));
        assert!(
            matches!(self.received.try_recv().unwrap().event, AdapterEvent::PromptAccepted{turn_id} if turn_id=="turn-1")
        );
        assert!(matches!(
            self.received.try_recv().unwrap().event,
            AdapterEvent::ForegroundRunning
        ));
    }
    fn request(id: &str) -> Value {
        json!({"type":"control_request","request_id":id, "session_id":"s",
            "request":{"subtype":"can_use_tool","tool_name":"Read","tool_use_id":format!("item-{id}"),
                "input":{"file_path":"private\n一","offset":1}}})
    }
    fn open(&mut self, id: &str) -> PendingPermission {
        self.frame(Self::request(id));
        assert!(
            matches!(self.received.try_recv().unwrap().event,AdapterEvent::RequiresAction{request_id,..} if request_id==id)
        );
        self.state
            .lock()
            .unwrap()
            .pending_permissions
            .values()
            .find(|p| p.raw_request_id == id)
            .unwrap()
            .clone()
    }
    fn valid(&self, request: &PendingPermission) -> bool {
        current(&self.state.lock().unwrap(), 4, request)
    }
    fn cancel(&self, id: &str) {
        self.frame(json!({"type":"control_cancel_request","request_id":id}));
    }
}

#[test]
fn r561_only_the_original_user_replay_can_accept_a_claude_turn() {
    let mut p = Frames::new();
    for frame in [
        json!({"session_id":"other"}),
        json!({"parent_tool_use_id":"other"}),
        json!({"isReplay":false}),
        json!({"isSynthetic":true}),
        json!({"message":{"role":"assistant","content":"read this\n一"}}),
        json!({"message":{"role":"user","content":"read this"}}),
        json!({"message":{"role":"user","content":[{"type":"tool_result","content":"read this\n一"}]}}),
        json!({"message":{"role":"user","content":[{"type":"text","text":"read this\n一"},{"type":"text","text":""}]}}),
    ] {
        let mut raw = json!({"type":"user","message":{"role":"user","content":"read this\n一"}});
        raw.as_object_mut()
            .unwrap()
            .extend(frame.as_object().unwrap().clone());
        p.frame(raw);
        assert!(p.received.try_recv().is_err());
    }
    p.replay();
    p.state.lock().unwrap().emitted_assistant_usage_in_turn = true;
    p.frame(json!({"type":"user","message":{"role":"user","content":"read this\n一"}}));
    assert!(p.received.try_recv().is_err());
    assert!(p.state.lock().unwrap().emitted_assistant_usage_in_turn);
    let request = p.open("7");
    assert!(p.valid(&request));
    p.frame(json!({"type":"result","session_id":"s","subtype":"success"}));
    assert!(!p.valid(&request));
    assert!(p.state.lock().unwrap().replayed_turn.is_none());
}

#[test]
fn r561_cancel_never_uses_a_numeric_alias_another_session_or_a_newer_tool() {
    let mut p = Frames::new();
    p.replay();
    let first = p.open("7");
    let second = p.open("8");
    for (name, value) in [
        ("request_id", json!(7)),
        ("session_id", json!("wrong")),
        ("session_id", Value::Null),
        ("tool_use_id", json!("item-8")),
        ("turn_id", json!("turn-2")),
    ] {
        let mut event = json!({"type":"control_cancel_request","request_id":"7"});
        event[name] = value;
        p.frame(event);
        assert!(p.valid(&first) && p.valid(&second));
        assert!(p.received.try_recv().is_err());
    }
    p.cancel("7");
    let canceled = p.received.try_recv().unwrap();
    assert_eq!(
        (canceled.context_generation, canceled.attempt_epoch),
        (4, 3)
    );
    assert_eq!(canceled.turn_ref.as_deref(), Some("turn-1"));
    assert!(
        matches!(canceled.event, AdapterEvent::ClaudeRequestCleared{request_id,item_id}
        if request_id=="7" && item_id=="item-7")
    );
    p.cancel("7");
    assert!(p.received.try_recv().is_err());
    assert!(!p.valid(&first) && p.valid(&second));
    assert!(p.replies.try_recv().is_err());
    p.frame(Frames::request("7"));
    assert!(matches!(
        p.received.try_recv().unwrap().event,
        AdapterEvent::Disconnected { .. }
    ));
    assert!(!p.valid(&first) && !p.valid(&second));
}

#[test]
fn r561_an_unaccepted_request_or_missing_actual_tool_input_cannot_be_authorized() {
    for variant in 0..4 {
        let mut p = Frames::new();
        let mut frame = Frames::request("7");
        if variant > 0 {
            p.replay();
        }
        match variant {
            1 => {
                frame["request"].as_object_mut().unwrap().remove("input");
            }
            2 => frame["request"]["input"] = json!(["private"]),
            3 => frame["request_id"] = json!(7),
            _ => {}
        }
        p.frame(frame);
        assert!(matches!(
            p.received.try_recv().unwrap().event,
            AdapterEvent::Disconnected { .. }
        ));
        assert!(p.state.lock().unwrap().pending_permissions.is_empty());
        let raw: Value = serde_json::from_str(&p.replies.try_recv().unwrap().payload).unwrap();
        assert_eq!(raw["response"]["subtype"], "error");
        assert!(!raw.to_string().contains("private"));
    }
}

#[test]
fn r561_a_claude_response_is_bound_to_the_unchanged_input_and_active_turn() {
    let mut p = Frames::new();
    p.replay();
    let item = p.open("7");
    let allow: Value = serde_json::from_str(&response(&item, true)).unwrap();
    assert_eq!(
        allow,
        json!({"type":"control_response","response":{"subtype":"success","request_id":"7",
        "response":{"behavior":"allow","updatedInput":item.tool_input}}})
    );
    let deny: Value = serde_json::from_str(&response(&item, false)).unwrap();
    assert_eq!(deny["response"]["response"]["behavior"], "deny");
    assert!(!deny.to_string().contains("private"));
    for i in 0..6 {
        let mut other = item.clone();
        match i {
            0 => other.raw_request_id = json!(7),
            1 => other.key.actor_generation = 5,
            2 => other.tool_input["file_path"] = json!("changed"),
            3 => other.tool_name = "Write".into(),
            4 => other.key.turn_ref = Some("turn-2".into()),
            _ => other.key.tool_call_id = Some("item-8".into()),
        }
        assert!(!p.valid(&other));
    }
    assert!(p.valid(&item));
    p.state
        .lock()
        .unwrap()
        .start_prompt("turn-2".into(), "next");
    assert!(!p.valid(&item));
}

#[tokio::test]
async fn r561_peer_withdrawal_during_a_stalled_write_cannot_complete_the_json_on_eof() {
    use std::task::{Context, Waker};
    let mut p = Frames::new();
    p.replay();
    let item = p.open("7");
    let payload = response(&item, true);
    let (mut writer, mut reader) = tokio::io::duplex(payload.len() - 1);
    let state = p.state.clone();
    let (ack, rx) = tokio::sync::oneshot::channel();
    let frame = WriterFrame {
        payload: payload.clone(),
        ack: Some(ack),
        guard: Some(Box::new(move || current(&state.lock().unwrap(), 4, &item))),
    };
    let mut send = Box::pin(frame.write(&mut writer));
    assert!(
        send.as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    p.cancel("7");
    let mut prefix = vec![0; payload.len() - 1];
    reader.read_exact(&mut prefix).await.unwrap();
    assert!(!send.await);
    assert!(rx.await.unwrap().is_err());
    drop(writer);
    assert_eq!(reader.read_to_end(&mut prefix).await.unwrap(), 0);
    assert_eq!(prefix, &payload.as_bytes()[..payload.len() - 1]);
    assert!(serde_json::from_slice::<Value>(&prefix).is_err());
}

#[tokio::test]
async fn r561_closed_ack_discards_a_queued_answer_and_a_complete_write_gets_one_receipt() {
    for closed in [true, false] {
        let mut p = Frames::new();
        p.replay();
        let item = p.open("once");
        let payload = response(&item, false);
        let (ack, rx) = tokio::sync::oneshot::channel();
        let mut receipt = Some(rx);
        if closed {
            drop(receipt.take());
        }
        let mut bytes = Vec::new();
        let frame = WriterFrame {
            payload: payload.clone(),
            ack: Some(ack),
            guard: Some(Box::new(|| true)),
        };
        assert_eq!(frame.write(&mut bytes).await, !closed);
        if let Some(result) = receipt {
            assert!(result.await.unwrap().is_ok());
            assert_eq!(bytes, format!("{payload}\n").as_bytes());
        } else {
            assert!(bytes.is_empty());
        }
    }
}
