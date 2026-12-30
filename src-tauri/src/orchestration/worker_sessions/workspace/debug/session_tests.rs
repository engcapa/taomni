//! Synthetic protocol transcripts exercise validation only. Real GDB,
//! executable launch and child exit are separate hosted requirements.
use super::{program::Sample, session::trace};
use serde_json::{Value, json};

const FILE: &str = "/review/source.c";

fn sample() -> Sample {
    Sample {
        name: "count".into(),
        line: 3,
        next: 4,
        count: 1,
        prior: 41,
        after: 42,
    }
}

fn reply(id: u32, cmd: &str, body: Value) -> Value {
    json!({"type":"response","request_seq":id,"command":cmd,"success":true,"body":body})
}
fn event(kind: &str, body: Value) -> Value {
    json!({"type":"event","event":kind,"body":body})
}

fn frames() -> Vec<Value> {
    let at = json!({"path":FILE,"name":"source.c"});
    let stopped =
        json!({"threadId":1,"allThreadsStopped":true,"reason":"breakpoint","hitBreakpointIds":[5]});
    let mut rows = vec![
        reply(
            1,
            "initialize",
            json!({"supportsConfigurationDoneRequest":true,"supportsEvaluateForHovers":true,"supportTerminateDebuggee":true}),
        ),
        event("initialized", Value::Null),
        reply(2, "configurationDone", Value::Null),
        event("output", json!({"output":"local incidental diagnostic"})),
        reply(3, "launch", Value::Null),
        event("stopped", stopped.clone()),
        reply(
            4,
            "setBreakpoints",
            json!({"breakpoints":[{"id":5,"verified":true,"source":at,"line":3}]}),
        ),
        event("stopped", stopped),
        reply(5, "continue", Value::Null),
    ];
    for (start, line, n) in [(6, 3, "41"), (11, 4, "42")] {
        rows.extend([
            reply(start,"stackTrace",json!({"stackFrames":[{"source":at,"id":0,"name":"main","line":line}]})),
            reply(start+1,"scopes",json!({"scopes":[{"presentationHint":"locals","variablesReference":line,"namedVariables":1,"expensive":false},
                {"presentationHint":"registers","variablesReference":7}]})),
            reply(start+2,"variables",json!({"variables":[{"type":"int","value":n,"name":"count","variablesReference":0}]})),
            reply(start+3,"evaluate",json!({"type":"int","result":n,"variablesReference":0})),
        ]);
        if start == 6 {
            rows.extend([
                reply(10, "next", Value::Null),
                event(
                    "stopped",
                    json!({"reason":"step","threadId":1,"allThreadsStopped":true}),
                ),
            ]);
        }
    }
    rows.push(event("terminated", Value::Null));
    rows.push(reply(15, "disconnect", Value::Null));
    rows
}

fn encode(rows: Vec<Value>) -> Vec<u8> {
    let mut result = Vec::new();
    for (index, mut row) in rows.into_iter().enumerate() {
        row["seq"] = json!(index + 1);
        let body = row.to_string();
        result
            .extend_from_slice(format!("Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes());
    }
    result
}

async fn rejected(bytes: &[u8]) {
    assert!(
        trace(bytes, Vec::new(), &sample(), || Ok(()))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn r921_only_the_exact_two_stops_and_both_independent_readouts_can_supply_a_debug_sample() {
    let mut output = Vec::new();
    let result = trace(encode(frames()).as_slice(), &mut output, &sample(), || {
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(result, (41, 42));
    let sent = String::from_utf8(output).unwrap();
    assert_eq!(sent.matches("Content-Length: ").count(), 15);
    assert_eq!(sent.matches("\"context\":\"hover\"").count(), 2);
    assert_eq!(sent.matches("\"expression\":\"count\"").count(), 2);
    assert!(sent.contains("\"terminateDebuggee\":true"));
    assert!(sent.contains("\"variablesReference\":3"));
    assert!(sent.contains("\"variablesReference\":4"));
    for key in [
        "local incidental diagnostic",
        "attach",
        "sourceReference",
        "repl",
        "registers",
        "readMemory",
        "setVariable",
        "/home/",
    ] {
        assert!(!sent.contains(key));
    }
}

#[tokio::test]
async fn r921_stop_thread_line_expression_type_or_value_substitution_yields_no_observation() {
    for (i, pointer, bad) in [
        (0, "/body/supportsEvaluateForHovers", json!(false)),
        (4, "/success", json!(false)),
        (5, "/body/reason", json!("exception")),
        (6, "/body/breakpoints/0/verified", json!(false)),
        (
            6,
            "/body/breakpoints/0/source/path",
            json!("/review/other.c"),
        ),
        (6, "/body/breakpoints/0/line", json!(4)),
        (7, "/body/hitBreakpointIds", json!([6])),
        (7, "/body/threadId", json!(2)),
        (8, "/command", json!("launch")),
        (9, "/body/stackFrames/0/name", json!("caller")),
        (10, "/body/scopes/0/namedVariables", json!(20)),
        (11, "/body/variables/0/type", json!("char *")),
        (11, "/body/variables/0/name", json!("other")),
        (11, "/body/variables/0/value", json!("+41")),
        (12, "/body/result", json!("40")),
        (13, "/request_seq", json!(9)),
        (14, "/body/allThreadsStopped", json!(false)),
        (15, "/body/stackFrames/0/line", json!(3)),
        (16, "/body/scopes/0/presentationHint", json!("registers")),
        (17, "/body/variables/0/variablesReference", json!(1)),
        (18, "/body/result", json!("42\n")),
        (20, "/success", json!(false)),
    ] {
        let mut rows = frames();
        *rows[i].pointer_mut(pointer).unwrap() = bad;
        rejected(&encode(rows)).await;
    }
    let mut rows = frames();
    rows[17]["body"]["variables"][0]["value"] = json!("43");
    rows[18]["body"]["result"] = json!("43");
    rejected(&encode(rows)).await;
}

#[tokio::test]
async fn r921_ambiguous_or_unbounded_debug_frames_and_reverse_requests_are_never_serviced() {
    let valid = encode(frames());
    for n in [0, 1, 21, 26, 41, valid.len() / 2, valid.len() - 1] {
        rejected(&valid[..n]).await;
    }
    for text in [
        "Content-Length: 65537\r\n\r\n",
        "Content-Length: 02\r\n\r\n{}",
        "Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}",
        "Content-Length: 2\n\n{}",
    ] {
        rejected(text.as_bytes()).await;
    }
    for message in [
        event("stopped", json!({"threadId":1})),
        json!({"type":"request","command":"runInTerminal"}),
        reply(1, "initialize", json!({})),
    ] {
        let mut rows = frames();
        rows.insert(6, message);
        rejected(&encode(rows)).await;
    }
    let mut rows = frames();
    rows.extend((0..120).map(|_| event("output", Value::Null)));
    rejected(&encode(rows)).await;
    let mut rows = frames();
    rows.extend((0..10).map(|_| event("output", json!("a".repeat(63000)))));
    rejected(&encode(rows)).await;
    let first = frames().remove(0);
    let body = format!(r#"{{"seq":1,"s\u0065q":1,{}"#, &first.to_string()[1..]);
    let mut duplicate = format!("Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes();
    let len = encode(vec![first]).len();
    duplicate.extend_from_slice(&valid[len..]);
    rejected(&duplicate).await;
}

#[tokio::test]
async fn r921_authority_loss_before_the_step_or_between_frames_drops_even_a_matching_local_value() {
    use std::cell::Cell;
    let observed = Cell::new(0usize);
    let control = trace(encode(frames()).as_slice(), Vec::new(), &sample(), || {
        observed.set(observed.get() + 1);
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(control, (41, 42));
    // Before and after every frame, before each request and payload,
    // on completion of each command, and once more after adapter EOF.
    assert!(observed.get() >= 2 * frames().len() + 3 * 15 + 1);
    for cutoff in 0..observed.get() {
        let calls = Cell::new(0);
        let mut request = Vec::new();
        let result = trace(encode(frames()).as_slice(), &mut request, &sample(), || {
            if calls.get() >= cutoff {
                return Err(crate::orchestration::worker_sessions::Failure::Revoked);
            }
            calls.set(calls.get() + 1);
            Ok(())
        })
        .await;
        assert!(
            matches!(
                result,
                Err(crate::orchestration::worker_sessions::Failure::Revoked)
            ),
            "cutoff {cutoff}"
        );
        assert_eq!(calls.get(), cutoff);
        if cutoff == 0 {
            assert!(request.is_empty());
        }
    }
}

#[path = "series_frames.rs"]
mod multistep;
