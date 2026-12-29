use super::super::State;
use crate::orchestration::adapters::AdapterEvent;
use serde_json::{Value, json};

fn root(update: Value) -> Value {
    json!({"sessionId":"s","update":update})
}
fn state(phase: &str) -> Value {
    root(
        json!({"sessionUpdate":"state_update","state":phase,"stopReason":"end_turn","background":[]}),
    )
}
fn message(kind: &str, id: &str, text: &str) -> Value {
    let part = json!({"type":"text","text":text});
    root(json!({"sessionUpdate":kind,"messageId":id,
        "content":if kind.ends_with("_chunk"){part}else{json!([part])}}))
}

fn launch(early: bool) -> State {
    let mut session = State::default();
    session.capture_text();
    session
        .begin(3, "session/prompt", &json!({"sessionId":"s"}), Some("s"))
        .unwrap();
    session
        .observe(&message("user_message", "m", "question"), Some("s"))
        .unwrap();
    if early {
        session.accept(&json!({"messageId":"m"})).unwrap();
    }
    session.observe(&state("running"), Some("s")).unwrap();
    session.drain();
    session
}

fn part(session: &mut State, id: &str, text: &str) {
    session
        .observe(&message("agent_message_chunk", id, text), Some("s"))
        .unwrap();
}

fn finish(session: &mut State, reason: &str) {
    let mut idle = state("idle");
    idle["update"]["stopReason"] = json!(reason);
    session.observe(&idle, Some("s")).unwrap();
    let ended = session.drain();
    assert_eq!(
        ended,
        vec![AdapterEvent::ForegroundEnded {
            stop_reason: reason.to_owned()
        }]
    );
}

fn result(session: &State) -> Option<Vec<String>> {
    session.read_text(|answer| {
        assert_eq!(answer.prompt, 3);
        assert_eq!(answer.message, "m");
        answer.parts.iter().map(|s| s.to_string()).collect()
    })
}

#[tokio::test]
async fn r611_complete_updates_replace_only_one_id_and_chunks_follow_original_order() {
    let mut s = launch(true);
    part(&mut s, "m", "discarded");
    part(&mut s, "other", "two");
    s.observe(&message("agent_message", "m", "one"), Some("s"))
        .unwrap();
    part(&mut s, "m", " more");
    s.observe(
        &root(
            json!({"sessionUpdate":"agent_message","messageId":"m","_meta":{"ignored":"secret"}}),
        ),
        Some("s"),
    )
    .unwrap();
    assert!(result(&s).is_none());
    finish(&mut s, "end_turn");
    assert_eq!(result(&s).unwrap(), ["one more", "two"]);
    assert!(s.drain().is_empty());
    assert_eq!(result(&s).unwrap(), ["one more", "two"]);
}

#[tokio::test]
async fn r611_null_and_empty_content_retract_text_and_late_frames_invalidate_the_review() {
    for replacement in [Value::Null, json!([])] {
        let mut s = launch(true);
        part(&mut s, "one", "withdrawn");
        part(&mut s, "two", "retained");
        let erase =
            root(json!({"sessionUpdate":"agent_message","messageId":"one","content":replacement}));
        s.observe(&erase, Some("s")).unwrap();
        finish(&mut s, "end_turn");
        assert_eq!(result(&s).unwrap(), ["retained"]);
        s.observe(&erase, Some("s")).unwrap();
        assert!(result(&s).is_none());
    }
    let mut s = launch(true);
    part(&mut s, "m", "old");
    s.observe(&message("agent_message", "m", ""), Some("s"))
        .unwrap();
    finish(&mut s, "end_turn");
    assert!(result(&s).is_none());
}

#[tokio::test]
async fn r611_prompt_insertion_and_live_idle_are_both_required_and_can_arrive_in_either_order() {
    let mut s = launch(false);
    part(&mut s, "msg", "ready");
    s.observe(&state("idle"), Some("s")).unwrap();
    assert!(s.drain().is_empty());
    assert!(result(&s).is_none());
    s.accept(&json!({"messageId":"m"})).unwrap();
    assert!(result(&s).is_none());
    assert!(matches!(
        s.drain().as_slice(),
        [AdapterEvent::ForegroundEnded { .. }]
    ));
    assert_eq!(result(&s).unwrap(), ["ready"]);
    s.disconnect();
    assert!(result(&s).is_none());
    for reason in [
        "cancelled",
        "refusal",
        "max_tokens",
        "error",
        "complete",
        "",
    ] {
        let mut s = launch(true);
        part(&mut s, "answer", "not ready");
        let mut idle = state("idle");
        idle["update"]["stopReason"] = json!(reason);
        s.observe(&idle, Some("s")).unwrap();
        s.drain();
        assert!(result(&s).is_none());
    }
}

#[tokio::test]
async fn r611_opening_replay_foreign_sessions_thoughts_and_other_transports_are_not_outputs() {
    let mut s = State::default();
    s.capture_text();
    s.begin(1, "session/resume", &json!({"sessionId":"s"}), None)
        .unwrap();
    s.observe(&message("agent_message", "msg", "old answer"), None)
        .unwrap();
    s.observe(&root(json!({"sessionUpdate":"replay_complete"})), None)
        .unwrap();
    s.observe(&state("idle"), None).unwrap();
    assert_eq!(
        s.complete_open(1, &json!({})).unwrap().as_deref(),
        Some("s")
    );
    s.begin(3, "session/prompt", &json!({"sessionId":"s"}), Some("s"))
        .unwrap();
    s.observe(&message("user_message", "m", "question"), Some("s"))
        .unwrap();
    s.accept(&json!({"messageId":"m"})).unwrap();
    s.observe(&state("running"), Some("s")).unwrap();
    s.drain();
    let mut other = message("agent_message_chunk", "msg", "other");
    other["sessionId"] = json!("elsewhere");
    s.observe(&other, Some("s")).unwrap();
    for kind in ["agent_thought", "agent_thought_chunk"] {
        s.observe(&message(kind, "msg", "private"), Some("s"))
            .unwrap();
    }
    part(&mut s, "msg", "current");
    finish(&mut s, "end_turn");
    assert_eq!(result(&s).unwrap(), ["current"]);
    let mut off = launch(true);
    off.output = None;
    part(&mut off, "msg", "unrequested");
    finish(&mut off, "end_turn");
    assert!(result(&off).is_none());
}

#[tokio::test]
async fn r611_rejects_mixed_content_and_hidden_or_sensitive_text_without_partial_answers() {
    for bad in [
        json!([{"type":"image","data":"x"}]),
        json!([{"type":"text","text":"safe"},{"type":"resource","uri":"file:///hidden"}]),
        json!([{"type":"text","text":"safe","annotations":{"audience":["assistant"]}}]),
        json!([{"type":"text","text":"x\u{202e}"}]),
        json!([{"type":"text","text":"private\u{0}value"}]),
        json!([{"type":"text","text":"invalid\u{200d}"}]),
        json!({"type":"text","text":"not an array"}),
    ] {
        let mut s = launch(true);
        part(&mut s, "prior", "safe");
        s.observe(
            &root(json!({"sessionUpdate":"agent_message","messageId":"bad","content":bad})),
            Some("s"),
        )
        .unwrap();
        finish(&mut s, "end_turn");
        assert!(result(&s).is_none());
    }
    let mut s = launch(true);
    part(&mut s, "x", "AI");
    part(&mut s, "y", "za-sensitive");
    finish(&mut s, "end_turn");
    assert!(result(&s).is_none());
}

#[tokio::test]
async fn r611_limits_count_bytes_and_replacements_across_the_entire_answer() {
    let mut exact = launch(true);
    part(&mut exact, "msg", &"文".repeat(super::MAX_BYTES / 3));
    part(&mut exact, "msg", "xx");
    finish(&mut exact, "end_turn");
    assert_eq!(result(&exact).unwrap()[0].len(), super::MAX_BYTES);
    for test in ["large", "entries", "chunks", "replacements", "empty-id"] {
        let mut s = launch(true);
        match test {
            "large" => part(&mut s, "x", &"文".repeat(super::MAX_BYTES / 3 + 1)),
            "entries" => {
                for i in 0..9 {
                    part(&mut s, &i.to_string(), "a");
                }
            }
            "chunks" => {
                for _ in 0..129 {
                    part(&mut s, "x", "a");
                }
            }
            "replacements" => {
                for _ in 0..5 {
                    s.observe(
                        &message("agent_message", "x", &"x".repeat(super::MAX_BYTES)),
                        Some("s"),
                    )
                    .unwrap();
                }
            }
            _ => part(&mut s, "", "bad"),
        }
        finish(&mut s, "end_turn");
        assert!(result(&s).is_none(), "{test}");
    }
}

#[tokio::test]
async fn r611_cancel_close_deadline_and_second_prompt_destroy_prior_authority() {
    for reason in ["close", "expiry", "replace", "discard"] {
        let mut s = launch(true);
        part(&mut s, "x", "text");
        finish(&mut s, "end_turn");
        assert!(result(&s).is_some());
        match reason {
            "close" => s
                .begin(4, "session/close", &json!({"sessionId":"s"}), Some("s"))
                .unwrap(),
            "expiry" => s.output.as_mut().unwrap().pending.as_mut().unwrap().expires = 0,
            "replace" => s
                .begin(4, "session/prompt", &json!({"sessionId":"s"}), Some("s"))
                .unwrap(),
            _ => s.clear_text(),
        }
        assert!(result(&s).is_none());
    }
}

impl State {
    pub(in crate::orchestration::acp_actor) fn simulate_complete_turn(&mut self, rpc: u64) {
        self.begin(rpc, "session/prompt", &json!({"sessionId":"s"}), Some("s"))
            .unwrap();
        let id = format!("question-{rpc}");
        self.observe(&message("user_message", &id, "question"), Some("s"))
            .unwrap();
        self.accept(&json!({"messageId":id})).unwrap();
        self.observe(&state("running"), Some("s")).unwrap();
        self.drain();
        part(self, &format!("answer-{rpc}"), &format!("Response {rpc}"));
        finish(self, "end_turn");
    }
}
