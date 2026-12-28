use super::*;
use serde_json::json;

const KEY: &str = "disposable-example-credential";
const MODEL: &str = "test-model";

fn wire(v: &Value) -> String {
    format!(
        "event: {}\r\ndata: {v}\r\n\r\n",
        v["type"].as_str().unwrap()
    )
}

fn start() -> Value {
    json!({"type":"message_start","message":{"type":"message","role":"assistant","id":"m","model":MODEL,"content":[],"stop_reason":null}})
}
fn text(value: &str) -> Value {
    json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":value}})
}
fn packet() -> Vec<Value> {
    vec![
        start(),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        text("Hello 🌱"),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn"}}),
        json!({"type":"message_stop"}),
    ]
}
fn frames(values: &[Value]) -> String {
    values.iter().map(wire).collect()
}

#[test]
fn r166_message_text_precedes_a_fully_checked_terminal_across_utf8_and_crlf_splits() {
    let input = packet();
    let mut stream = Decoder::new(false, "{}").unwrap();
    let mut visible = Vec::new();
    for chunk in frames(&input).as_bytes().chunks(1) {
        visible.extend(stream.push(chunk, MODEL, KEY).unwrap());
    }
    let text = String::from_utf8(visible).unwrap();
    assert!(text.contains("Hello 🌱"));
    assert!(!text.contains("message_delta") && !text.contains("message_stop"));
    let final_batch = String::from_utf8(stream.finish().unwrap()).unwrap();
    assert!(final_batch.contains("message_delta") && final_batch.contains("message_stop"));
    for invalid in [
        frames(&input[..5]),
        frames(&input[1..]),
        frames(&input) + ":trailing",
        frames(&input) + &wire(&json!({"type":"ping"})),
        frames(&input).replace("text_delta", "unsupported"),
        frames(&input).replace("event: content_block_delta", "event: message_stop"),
        frames(&input).replace("event: message_start", "retry: 1"),
        frames(&input).replace("Hello", "bad\rvalue"),
        frames(&input).replace(MODEL, "wrong"),
    ] {
        assert!(
            verify(invalid.as_bytes(), MODEL, KEY, false).is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn r166_message_tool_calls_wait_for_valid_json_approved_name_and_clean_completion() {
    let mut input = packet();
    input[1]["content_block"] = json!({"type":"tool_use","name":"Read","id":"t","input":{}});
    input[2]["delta"] = json!({"type":"input_json_delta","partial_json":"{\"path\":\"a\"}"});
    input[4]["delta"]["stop_reason"] = json!("tool_use");
    let request = r#"{"tools":[{"name":"Read"}]}"#;
    let mut stream = Decoder::new(false, request).unwrap();
    let shown = stream.push(frames(&input).as_bytes(), MODEL, KEY).unwrap();
    assert!(!String::from_utf8(shown).unwrap().contains("Read"));
    assert!(
        String::from_utf8(stream.finish().unwrap())
            .unwrap()
            .contains("Read")
    );
    assert!(verify(frames(&input).as_bytes(), MODEL, KEY, false).is_err());
    for (index, key, replacement) in [
        (1, "/content_block/name", json!("other")),
        (2, "/index", json!(3)),
        (2, "/delta/partial_json", json!("{")),
        (4, "/delta/stop_reason", json!("end_turn")),
    ] {
        let mut bad = input.clone();
        *bad[index].pointer_mut(key).unwrap() = replacement;
        let mut stream = Decoder::new(false, request).unwrap();
        assert!(stream.push(frames(&bad).as_bytes(), MODEL, KEY).is_err());
    }
}

#[test]
fn r166_stream_withholds_secret_prefixes_and_rejects_an_escaped_or_fragmented_echo() {
    let mut parser = Decoder::new(false, "{}").unwrap();
    parser
        .push(frames(&packet()[..2]).as_bytes(), MODEL, KEY)
        .unwrap();
    let prefix = wire(&text("ordinary disposable-exam"));
    assert!(
        parser
            .push(prefix.as_bytes(), MODEL, KEY)
            .unwrap()
            .is_empty()
    );
    let suffix = wire(&text("ple-credential"));
    assert!(parser.push(suffix.as_bytes(), MODEL, KEY).is_err());
    let body = frames(&packet()).replace("Hello 🌱", r#"\u0064isposable-example-credential"#);
    assert!(verify(body.as_bytes(), MODEL, KEY, false).is_err());
    let mut long = Decoder::new(false, "{}").unwrap();
    long.received = MAX_RESPONSE as usize - 1;
    assert!(long.push(b"ab", MODEL, KEY).is_err());
    let mut many = Decoder::new(false, "{}").unwrap();
    many.frames = MAX_EVENTS;
    assert!(many.push(wire(&start()).as_bytes(), MODEL, KEY).is_err());
}

fn codex() -> Vec<Value> {
    let head = json!({"id":"resp","object":"response","status":"in_progress","store":false,"output":[],"model":MODEL});
    let part = json!({"type":"output_text","text":""});
    let mut item = json!({"type":"message","id":"m","role":"assistant","content":[]});
    let mut events = vec![
        json!({"type":"response.created","response":head}),
        json!({"type":"response.output_item.added","output_index":0,"item":item}),
        json!({"type":"response.content_part.added","output_index":0,"content_index":0,"item_id":"m","part":part}),
        json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"item_id":"m","delta":"ok"}),
        json!({"type":"response.output_text.done","output_index":0,"content_index":0,"item_id":"m","text":"ok"}),
    ];
    let complete = json!({"type":"output_text","text":"ok"});
    item["content"] = json!([complete]);
    let mut last = head;
    last["status"] = json!("completed");
    last["output"] = json!([item]);
    events.extend([
        json!({"type":"response.content_part.done","output_index":0,"content_index":0,"item_id":"m","part":complete}),
        json!({"type":"response.output_item.done","output_index":0,"item":item}),
        json!({"type":"response.completed","response":last}),
    ]);
    for (i, event) in events.iter_mut().enumerate() {
        event["sequence_number"] = json!(i);
    }
    events
}

#[test]
fn r166_codex_binds_output_items_parts_and_final_text_before_terminal_release() {
    let valid = codex();
    let mut decoder = Decoder::new(true, "{}").unwrap();
    let mut output = vec![];
    for part in frames(&valid).as_bytes().chunks(7) {
        output.extend(decoder.push(part, MODEL, KEY).unwrap());
    }
    let provisional = String::from_utf8(output).unwrap();
    assert!(provisional.contains("response.output_text.delta"));
    assert!(!provisional.contains("response.completed"));
    assert!(
        String::from_utf8(decoder.finish().unwrap())
            .unwrap()
            .contains("response.completed")
    );
    for (n, field, value) in [
        (1, "/output_index", json!(1)),
        (2, "/item_id", json!("second")),
        (3, "/content_index", json!(1)),
        (4, "/text", json!("changed")),
        (5, "/part/text", json!("changed")),
        (6, "/item/id", json!("second")),
        (6, "/item/content/0/text", json!("replaced")),
        (7, "/response/output/0/id", json!("foreign")),
        (7, "/response/output/0/content/0/text", json!("other")),
    ] {
        let mut bad = valid.clone();
        *bad[n].pointer_mut(field).unwrap() = value;
        assert!(
            verify(frames(&bad).as_bytes(), MODEL, KEY, true).is_err(),
            "{n}"
        );
    }
}
