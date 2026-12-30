//! Synthetic, bounded LSP messages. No clangd or external process is launched.
use super::*;
const SOURCE: &[u8] = b"#include \"math.hpp\"\nint main() { return total(); }\n";
const MATH: &str = "file:///review/math.hpp";
fn range(n: u32) -> Value {
    json!({"start":{"line":1,"character":n},"end":{"line":1,"character":n+5}})
}
fn frames() -> Vec<Value> {
    vec![
        json!({"jsonrpc":"2.0","id":1,"result":{"capabilities":{"definitionProvider":true,
            "referencesProvider":true,"renameProvider":true,"positionEncoding":"utf-16"},
            "serverInfo":{"name":"clangd","version":"Ubuntu clangd version 18.1.3 linux"}}}),
        json!({"jsonrpc":"2.0","id":2,"result":[{"uri":MATH,"range":range(11)}]}),
        json!({"jsonrpc":"2.0","id":3,"result":[{"uri":URI,"range":range(20)}]}),
        json!({"jsonrpc":"2.0","id":4,"result":{"changes":{
            (URI):[{"newText":"amount","range":range(20)}],
            (MATH):[{"newText":"amount","range":range(11)}]}}}),
        json!({"jsonrpc":"2.0","id":5,"result":null}),
    ]
}

async fn exchange_rename(frames: &[Value], duplicate: bool) -> (bool, Vec<u8>) {
    let mut wire = Vec::new();
    for frame in frames {
        if duplicate && frame["id"] == 4 {
            let text = frame.to_string().replacen(
                "\"newText\":",
                r#""new\u0054ext":"other","newText":"#,
                1,
            );
            assert!(text.contains("other"));
            wire.extend_from_slice(
                format!("Content-Length: {}\r\n\r\n{text}", text.len()).as_bytes(),
            );
        } else {
            send(&mut wire, frame.clone()).await.unwrap();
        }
    }
    let q = serde_json::from_value(
        json!({"identifier":"total","replacement":"amount","dryRun":true,
        "position":{"line":1,"character":20}}),
    )
    .unwrap();
    let files = vec![(
        "math.hpp".to_string(),
        Zeroizing::new(b"#pragma once\ninline int total() { return 7; }\n".to_vec()),
    )];
    let mut output = Vec::new();
    let answer = exchange_unit(
        wire.as_slice(),
        &mut output,
        Recipe::CppRenamePreview,
        &q,
        SOURCE,
        Some(Headers::Tree(&files)),
        "bound".into(),
    )
    .await;
    (answer.is_ok(), output)
}

#[tokio::test]
async fn r1026_preview_opens_only_the_selected_source_then_checks_definition_references_and_rename()
{
    let (ok, out) = exchange_rename(&frames(), false).await;
    assert!(ok);
    assert!(!String::from_utf8_lossy(&out).contains("return 7"));
    let mut messages = Messages::new(out.as_slice());
    for method in [
        "initialize",
        "initialized",
        "textDocument/didOpen",
        "textDocument/definition",
        "textDocument/references",
        "textDocument/rename",
        "textDocument/didClose",
        "shutdown",
        "exit",
    ] {
        let row = messages.read().await.unwrap();
        assert_eq!(row["method"], method);
        if method.starts_with("textDocument/") {
            assert_eq!(row["params"]["textDocument"]["uri"], URI);
        }
        if method == "initialize" {
            assert_eq!(
                row["params"]["capabilities"]["workspace"]["applyEdit"],
                false
            );
        }
        if method == "textDocument/rename" {
            assert_eq!(row["id"], 4);
            assert_eq!(row["params"]["newName"], "amount");
            assert_eq!(row["params"]["position"], json!({"line":1,"character":20}));
        }
        if method == "textDocument/references" {
            assert_eq!(row["params"]["context"]["includeDeclaration"], true);
        }
        if method == "shutdown" {
            assert_eq!(row["id"], 5);
        }
    }
}

#[tokio::test]
async fn r1026_preview_stops_before_rename_for_incomplete_capabilities_or_mismatched_earlier_answers()
 {
    for bad in 0..9 {
        let mut rows = frames();
        match bad {
            0 => rows[0]["result"]["capabilities"]["definitionProvider"] = json!(false),
            1 => rows[0]["result"]["capabilities"]["referencesProvider"] = json!(false),
            2 => rows[0]["result"]["capabilities"]["renameProvider"] = json!(false),
            3 => rows[0]["result"]["capabilities"]["positionEncoding"] = json!("utf-8"),
            4 => rows[1]["result"][0]["uri"] = json!("file:///review/else.hpp"),
            5 => rows[2]["result"][0]["uri"] = json!(MATH),
            6 => rows[2]["result"][0]["range"] = range(21),
            7 => rows[2]["result"] = json!([]),
            _ => rows.insert(
                2,
                json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics",
                "params":{"uri":URI,"version":1,"diagnostics":[{"severity":1}]}}),
            ),
        }
        let (ok, out) = exchange_rename(&rows, false).await;
        assert!(!ok, "{bad}");
        assert!(!String::from_utf8_lossy(&out).contains("textDocument/rename"));
    }
}

#[tokio::test]
async fn r1026_rename_rejects_unsolicited_work_duplicates_partial_edits_and_late_protocol_errors() {
    for bad in 0..8 {
        let mut rows = frames();
        match bad {
            0 => {
                rows[3] = json!({"jsonrpc":"2.0","id":4,"method":"workspace/applyEdit","params":{}})
            }
            1 => rows[3]["result"]["changes"][MATH] = json!([]),
            2 => rows[3]["result"]["changes"][MATH][0]["newText"] = json!("other"),
            3 => rows[3]["id"] = json!(3),
            4 => rows[4]["result"] = json!({}),
            5 => rows.push(json!({"jsonrpc":"2.0","id":6,"result":null})),
            6 => rows.insert(
                4,
                json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics",
                "params":{"uri":URI,"version":2,"diagnostics":[]}}),
            ),
            _ => (),
        }
        let (ok, out) = exchange_rename(&rows, bad == 7).await;
        assert!(!ok, "{bad}");
        assert!(!String::from_utf8_lossy(&out).contains("workspace/applyEdit"));
    }
}
