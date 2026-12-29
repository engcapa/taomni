//! Real protocol frames and the interpreter use only in-memory streams.
use super::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{self, Cursor};

const INIT: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":2,"capabilities":{}}}"#;
const NEW: &str =
    r#"{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"/","mcpServers":[]}}"#;
const BODY: &str = r#"{"version":1,"entries":[{"ordinal":1,"text":"public 文字"},{"ordinal":2,"text":"line\n2"}]}"#;
const MARKER: &str = "\0taomni.reviewed-workspace.v1\n";
const CLOSE: &str =
    r#"{"jsonrpc":"2.0","id":4,"method":"session/close","params":{"sessionId":"s"}}"#;

fn descriptor(body: &str) -> Value {
    json!({"untrustedReadOnlyWorkspace":{
        "version":1,"descriptor":3,"count":2,"sha256":hex::encode(Sha256::digest(body))
    }})
}

fn prompt(block: Option<Value>) -> String {
    let mut blocks = vec![json!({"type":"text","text":format!("request {MARKER}")})];
    if let Some(meta) = block {
        blocks.push(json!({"type":"text","text":meta.to_string()}));
    }
    json!({"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{"sessionId":"s","prompt":blocks}}).to_string()
}

fn packet(body: &str, meta: Value) -> String {
    format!("{INIT}\n{NEW}\n{MARKER}{body}\n{}\n", prompt(Some(meta)))
}

fn approved() -> String {
    packet(BODY, descriptor(BODY))
}

fn input(data: String) -> workspace::Input {
    workspace::Input::new(Cursor::new(data.into_bytes()))
}

fn receive(input: &mut workspace::Input, expected: &str) {
    let mut line = vec![0u8; expected.len() + 1];
    let got = input.read_command(&mut line).unwrap();
    assert_eq!(got, line.len());
    assert_eq!(line, format!("{expected}\n").as_bytes());
}

#[test]
fn r431_wasi_hides_prelude_until_the_complete_prompt_and_consumes_once() {
    let packet = approved() + CLOSE + "\n";
    let mut reader = input(packet);
    let visible = format!("{INIT}\n{NEW}\n{}\n", prompt(Some(descriptor(BODY))));
    for byte in visible.bytes() {
        assert!(!reader.available());
        let mut b = [0];
        assert!(reader.read_snapshot(&mut b).is_err());
        assert_eq!(reader.read_command(&mut b).unwrap(), 1);
        assert_eq!(b, [byte]);
    }
    assert!(reader.available());
    let mut received = Vec::new();
    let mut part = [0; 7];
    loop {
        let n = reader.read_snapshot(&mut part).unwrap();
        if n == 0 {
            break;
        }
        received.extend_from_slice(&part[..n]);
    }
    assert_eq!(received, BODY.as_bytes());
    assert_eq!(reader.read_snapshot(&mut part).unwrap(), 0);
    receive(&mut reader, CLOSE);
    assert!(!reader.available());
    assert!(reader.read_snapshot(&mut part).is_err());
}

#[test]
fn r431_wasi_text_only_requests_never_activate_a_descriptor_or_allow_late_delivery() {
    let text = prompt(None);
    let mut plain = input(format!("{INIT}\n{NEW}\n{text}\n{MARKER}{BODY}\n{text}\n"));
    for line in [INIT, NEW, &text] {
        receive(&mut plain, line);
        assert!(!plain.available());
    }
    assert!(plain.read_command(&mut [0; 4]).is_err());
    assert!(plain.read_command(&mut [0; 4]).is_err());
    let mut duplicate = input(approved() + MARKER + BODY + "\n");
    for line in [INIT, NEW, &prompt(Some(descriptor(BODY)))] {
        receive(&mut duplicate, line);
    }
    assert!(duplicate.available());
    assert!(duplicate.read_command(&mut [0; 4]).is_err());
    assert!(!duplicate.available());
}

fn rejected(data: String) {
    let mut reader = input(data);
    let mut buf = [0u8; 4096];
    for _ in 0..4 {
        match reader.read_command(&mut buf) {
            Err(_) => {
                assert!(!reader.available());
                assert!(reader.read_snapshot(&mut buf).is_err());
                return;
            }
            Ok(n) => assert!(n > 0 && !reader.available()),
        }
    }
    panic!("invalid frame admitted");
}

#[test]
fn r431_wasi_rejects_wrong_session_order_incomplete_bytes_or_forged_prompt_binding() {
    let good = approved();
    for bad in [
        good.replace(INIT, NEW),
        good.replace("\"protocolVersion\":2", "\"protocolVersion\":1"),
        good.replace("\"cwd\":\"/\"", "\"cwd\":\"/Users/example\""),
        good.replace("\"mcpServers\":[]", "\"mcpServers\":[{}]"),
        good.replace("\"id\":3", "\"id\":4"),
        good.replace("\"id\":3", "\"id\":3,\"id\":3"),
        good.replace(
            r#"\"descriptor\":3"#,
            r#"\"descriptor\":3,\"descriptor\":3"#,
        ),
        good.replace("session/prompt", "session/resume"),
        good.replace(MARKER, ""),
        good.replace(BODY, ""),
        good.replace("public", "changed"),
        good.trim_end().to_string(),
        format!("{INIT}\n{NEW}\n{MARKER}"),
        format!("{INIT}\n{NEW}\n{MARKER}{BODY}\n"),
        format!("{INIT}\n{NEW}\n{MARKER}{BODY}\n{}\n", prompt(None)),
        format!("{INIT}\n{NEW}\n{}\n", prompt(Some(descriptor(BODY)))),
        format!("{INIT}\n{NEW}\n{MARKER}{}\n", "x".repeat(128 * 1024 + 1)),
        format!("{}\n", "x".repeat(512 * 1024 + 1)),
    ] {
        rejected(bad);
    }
    for (key, value) in [
        ("descriptor", json!(0)),
        ("count", json!(1)),
        ("file", json!("name")),
        ("sha256", json!("stale")),
    ] {
        let mut meta = descriptor(BODY);
        meta["untrustedReadOnlyWorkspace"][key] = value;
        rejected(packet(BODY, meta));
    }
}

#[test]
fn r431_wasi_requires_an_exact_anonymous_bounded_snapshot_even_with_matching_hash() {
    let x = "x".repeat(16 * 1024);
    for body in [
        BODY.replace("\"version\":1", "\"version\":2"),
        BODY.replace("\"version\":1", "\"version\":1,\"version\":1"),
        BODY.replace("\"entries\"", "\"lease\":true,\"entries\""),
        BODY.replace("\"ordinal\":2", "\"ordinal\":1"),
        BODY.replace("\"ordinal\":1", "\"path\":\"host\",\"ordinal\":1"),
        BODY.replace("public 文字", " "),
        BODY.replace("public 文字", r"text\u0000"),
        BODY.replace("public 文字", r"text\r"),
        BODY.replace("public 文字", "te\u{200b}xt"),
        BODY.replace("public 文字", &format!("{x}x")),
        BODY.replace("public 文字", &x)
            .replace(r"line\n2", &x)
            .replace("]}", r#",{"ordinal":3,"text":"z"}]}"#),
        r#"{"version":1,"entries":[{"ordinal":1,"text":"one"}]}"#.to_owned(),
    ] {
        let mut meta = descriptor(&body);
        meta["untrustedReadOnlyWorkspace"]["count"] = json!(
            serde_json::from_str::<Value>(&body).unwrap()["entries"]
                .as_array()
                .unwrap()
                .len()
        );
        rejected(packet(&body, meta));
    }
}

fn guest(body: &str) -> Vec<u8> {
    wat::parse_str(format!(r#"(module
      (import "wasi_snapshot_preview1" "fd_read" (func $read (param i32 i32 i32 i32) (result i32)))
      (import "wasi_snapshot_preview1" "fd_write" (func $write (param i32 i32 i32 i32) (result i32)))
      (import "wasi_snapshot_preview1" "fd_prestat_get" (func $pre (param i32 i32) (result i32)))
      (import "wasi_snapshot_preview1" "fd_fdstat_get" (func $stat (param i32 i32) (result i32)))
      (import "wasi_snapshot_preview1" "fd_seek" (func $seek (param i32 i64 i32 i32) (result i32)))
      (memory (export "memory") 1)
      (func $rc (param $actual i32) (param $expect i32)
         (if (i32.ne (local.get $actual) (local.get $expect)) (then unreachable)))
      (func $next
        (call $rc (call $read (i32.const 0) (i32.const 0) (i32.const 1) (i32.const 8)) (i32.const 0)))
      (func (export "_start")
        (i32.store (i32.const 0) (i32.const 128))
        (i32.store (i32.const 4) (i32.const 4096))
        {body}))"#)).unwrap()
}

#[test]
fn r431_wasi_interpreter_limits_reads_to_a_virtual_stream_without_directory_or_write_rights() {
    let before = r#"
        (call $rc (call $stat (i32.const 3) (i32.const 32)) (i32.const 8))
        (call $next)
        (call $next)
        (call $rc (call $read (i32.const 3) (i32.const 0) (i32.const 1) (i32.const 8)) (i32.const 8))
        (call $next)
    "#;
    let check = format!(
        r#"{before}
        (call $rc (call $stat (i32.const 3) (i32.const 32)) (i32.const 0))
        (call $rc (i32.load8_u (i32.const 32)) (i32.const 4))
        (call $rc (i32.load (i32.const 40)) (i32.const 2))
        (call $rc (i32.load (i32.const 48)) (i32.const 0))
        (call $rc (call $pre (i32.const 3) (i32.const 32)) (i32.const 8))
        (call $rc (call $write (i32.const 3) (i32.const 0) (i32.const 1) (i32.const 8)) (i32.const 8))
        (call $rc (call $seek (i32.const 3) (i64.const 0) (i32.const 0) (i32.const 8)) (i32.const 70))
        (call $rc (call $read (i32.const 3) (i32.const 0) (i32.const 1) (i32.const 8)) (i32.const 0))
        (call $rc (i32.load (i32.const 8)) (i32.const {}))
        (call $rc (i32.load8_u (i32.const 128)) (i32.const 123))
        (call $rc (call $read (i32.const 3) (i32.const 0) (i32.const 1) (i32.const 8)) (i32.const 0))
        (call $rc (i32.load (i32.const 8)) (i32.const 0))
        (call $next)
        (call $rc (call $stat (i32.const 3) (i32.const 32)) (i32.const 8))
    "#,
        BODY.len()
    );
    let state = || {
        Context::offline_workspace(
            Cursor::new((approved() + CLOSE + "\n").into_bytes()),
            io::sink(),
            io::sink(),
        )
    };
    run(&guest(&check), state(), FUEL).unwrap();
    for addr in ["65535", "-1"] {
        let bad = format!(
            "{before}(drop (call $read (i32.const 3) (i32.const 0) (i32.const 1) (i32.const {addr})))"
        );
        assert!(run(&guest(&bad), state(), FUEL).is_err());
    }
    let denied = r#"(call $rc (call $read (i32.const 3) (i32.const 0) (i32.const 1) (i32.const 8)) (i32.const 8))"#;
    run(
        &guest(denied),
        Context::new(io::empty(), io::sink(), io::sink()),
        FUEL,
    )
    .unwrap();
}
