//! Only in-memory frames and transcript values. No actor is launched.
use super::*;
use crate::orchestration::usage_scanner::parse_claude_jsonl_entry;

fn observe(frames: &[Value]) -> (Vec<AdapterEvent>, SharedState) {
    let mut state = SharedState::new();
    state.session_id = Some("session".into());
    state.start_prompt("local-turn".into(), "input");
    assert!(
        state
            .accept_replay(&json!({"message":{"role":"user","content":"input"}}))
            .is_some()
    );
    let state = Arc::new(StdMutex::new(state));
    let (tx, mut rx) = broadcast::channel(32);
    let (control, mut replies) = mpsc::unbounded_channel();
    for value in frames {
        handle_stdout_frame(value, 2, 3, None, &state, &tx, &control);
    }
    assert!(replies.try_recv().is_err());
    let mut events = vec![];
    while let Ok(env) = rx.try_recv() {
        assert_eq!(env.session_ref, "session");
        assert_eq!(env.turn_ref.as_deref(), Some("local-turn"));
        assert_eq!(env.source_seq, events.len() as u64 + 1);
        events.push(env.event);
    }
    let state = Arc::try_unwrap(state).ok().unwrap().into_inner().unwrap();
    (events, state)
}

fn assistant(model: &str) -> Value {
    json!({"type":"assistant","requestId":"response","turnId":"native","session_id":"session",
    "message":{"model":model,"id":"message","usage":{
        "input_tokens":3,"cache_read_input_tokens":4,"cache_creation_input_tokens":5,"output_tokens":6
    }}})
}

fn result() -> Value {
    json!({"type":"result","subtype":"success","session_id":"session","request_id":"final",
        "model":"example","usage":{"input_tokens":11,"output_tokens":17}})
}

#[test]
fn r2876_synthetic_assistant_keeps_progress_and_real_turn_summary() {
    for mode in ["model", "message", "frame"] {
        let mut frame = assistant("example");
        match mode {
            "model" => frame["message"]["model"] = json!(" <synthetic> "),
            "message" => frame["message"]["isSynthetic"] = json!(true),
            _ => frame["isSynthetic"] = json!(true),
        }
        frame["message"]["content"] = json!([{"text":"still running"}]);
        let (progress, state) = observe(&[frame.clone()]);
        assert!(
            matches!(&progress[..], [AdapterEvent::ToolProgress{summary}] if summary=="still running")
        );
        assert!(!state.emitted_assistant_usage_in_turn);
        let (events, state) = observe(&[frame, result()]);
        assert!(matches!(&events[..], [
            AdapterEvent::ToolProgress{..},
            AdapterEvent::UsageObserved{input:11,output:17,model:Some(model),
                provider_request_id:Some(request),provider_message_id:None,..},
            AdapterEvent::ForegroundEnded{stop_reason}
        ] if model=="example" && request=="final" && stop_reason=="success"));
        assert!(state.active_turn_id.is_none());
    }
}

#[test]
fn r2877_real_request_in_either_order_excludes_the_cumulative_result_once() {
    let mut real = assistant("synthetic-data-model");
    real["isSynthetic"] = json!(false);
    let synthetic = assistant("<synthetic>");
    for frames in [
        [synthetic.clone(), real.clone(), result()],
        [real, synthetic, result()],
    ] {
        let (events, _) = observe(&frames);
        assert!(matches!(&events[..], [
            AdapterEvent::UsageObserved{input:3,cache_read:4,cache_write:5,output:6,model:Some(model),
                provider_request_id:Some(request),provider_message_id:Some(message),native_turn_id:Some(turn),..},
            AdapterEvent::ForegroundEnded{..}
        ] if model=="synthetic-data-model" && request=="response" && message=="message" && turn=="native"));
    }
}

#[test]
fn r2878_synthetic_result_never_bills_but_closes_the_turn_and_permissions() {
    for marker in [json!({"model":"<synthetic>"}), json!({"isSynthetic":true})] {
        let pending = json!({"type":"control_request","request_id":"pending","request":{
            "subtype":"can_use_tool","tool_name":"Read","tool_use_id":"tool","input":{}
        }});
        let mut end = result();
        end.as_object_mut()
            .unwrap()
            .extend(marker.as_object().unwrap().clone());
        end["is_error"] = json!(true);
        end["error"] = json!("authentication_failed");
        let (events, state) = observe(&[pending, end]);
        assert!(matches!(&events[..], [
            AdapterEvent::RequiresAction{..}, AdapterEvent::ForegroundEnded{stop_reason}
        ] if stop_reason=="authentication_failed"));
        assert_eq!(
            state.resume_mismatch,
            Some(ResumeOutcome::AuthenticationRequired)
        );
        assert!(state.pending_permissions.is_empty());
        assert!(state.active_turn_id.is_none() && state.replayed_turn.is_none());
    }
}

#[test]
fn r2878_no_model_is_not_a_synthetic_marker() {
    let mut end = result();
    end.as_object_mut().unwrap().remove("model");
    let (events, _) = observe(&[end]);
    assert!(matches!(
        &events[..],
        [
            AdapterEvent::UsageObserved {
                input: 11,
                output: 17,
                model: None,
                ..
            },
            AdapterEvent::ForegroundEnded { .. }
        ]
    ));
}

#[test]
fn r2879_transcript_filters_a_synthetic_assistant_before_reading_its_counters() {
    for mode in ["model", "message", "frame"] {
        let mut frame = assistant("example");
        match mode {
            "model" => frame["message"]["model"] = json!("<synthetic>"),
            "message" => frame["message"]["isSynthetic"] = json!(true),
            _ => frame["isSynthetic"] = json!(true),
        }
        frame["message"]["usage"]["input_tokens"] = json!(-1);
        assert!(
            parse_claude_jsonl_entry(&frame, "owner", "log", 1, 1, 100)
                .unwrap()
                .is_empty()
        );
    }
}

#[test]
fn r2879_same_identity_synthetic_snapshot_cannot_add_to_real_confirmed_usage() {
    let mut real = assistant("synthetic-data-model");
    real["sessionId"] = json!("session");
    real["isSynthetic"] = json!(false);
    real["message"]["usage"]["cache_creation"] = json!({
        "ephemeral_5m_input_tokens": 2, "ephemeral_1h_input_tokens": 3
    });
    let mut marked = real.clone();
    marked["isSynthetic"] = json!(true);
    marked["message"]["usage"]["output_tokens"] = json!(600);
    for frames in [[&marked, &real], [&real, &marked]] {
        let rows: Vec<_> = frames
            .into_iter()
            .enumerate()
            .flat_map(|(i, frame)| {
                parse_claude_jsonl_entry(frame, "owner", "log", 1, i + 1, 100).unwrap()
            })
            .collect();
        assert_eq!(rows.len(), 1);
        let row = &rows[0].0;
        assert_eq!(row.record_key, "claude:owner:session:message:response");
        assert_eq!(row.usage_quality, "confirmed");
        assert_eq!(
            (
                row.non_cached_input,
                row.cache_read,
                row.cache_write_5m,
                row.cache_write_1h,
                row.output
            ),
            (3, 4, 2, 3, 6)
        );
    }
}

#[test]
fn r2879_transcript_skips_only_the_marked_advisor_and_keeps_the_genuine_primary() {
    for extra in [
        json!({"model":"<synthetic>","input_tokens":100}),
        json!({"model":"example","isSynthetic":true,"output_tokens":-1}),
    ] {
        let mut frame = assistant("example");
        frame["message"]["usage"]["advisor_usage"] = extra;
        let rows = parse_claude_jsonl_entry(&frame, "owner", "log", 1, 1, 100).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0.non_cached_input, 3);
        assert_eq!(rows[0].0.output, 6);
        assert_eq!(rows[0].0.category, "primary");
        assert_eq!(rows[0].0.usage_quality, "confirmed");
    }
    let mut frame = assistant("example");
    frame["message"]["usage"]["advisor_usage"] = json!({"model":"real","input_tokens":9});
    let rows = parse_claude_jsonl_entry(&frame, "owner", "log", 1, 1, 100).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].0.category, "advisor");
    assert_eq!(rows[1].0.non_cached_input, 9);
    frame["message"]["usage"]["advisor_usage"]["input_tokens"] = json!(-1);
    assert!(parse_claude_jsonl_entry(&frame, "owner", "log", 1, 1, 100).is_none());
}
