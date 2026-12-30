//! Synthetic in-memory LSP frames. The hosted test runs clangd itself.
use super::*;

const SOURCE: &[u8] = b"#include \"math.hpp\"\nint main() { return total() + total(); }\n";
const HEADER: &[u8] = b"#pragma once\ninline int total() { return 7; }\n";
fn point(uri: &str, n: u32) -> Value {
    json!({"uri":uri,"range":{"start":{"line":1,"character":n},"end":{"line":1,"character":n+5}}})
}
fn frames() -> Vec<Value> {
    vec![
        json!({"jsonrpc":"2.0","id":1,"result":{"capabilities":{"definitionProvider":true,
            "referencesProvider":true,"positionEncoding":"utf-16"},
            "serverInfo":{"name":"clangd","version":"Ubuntu clangd version 18.1.3 linux"}}}),
        json!({"jsonrpc":"2.0","id":2,"result":[point("file:///review/math.hpp",11)]}),
        json!({"jsonrpc":"2.0","id":3,"result":[point(URI,20),point(URI,30)]}),
        json!({"jsonrpc":"2.0","id":4,"result":null}),
    ]
}
async fn exchange_test(rows: &[Value], recipe: Recipe) -> (bool, Vec<u8>) {
    let mut stream = Vec::new();
    for row in rows {
        send(&mut stream, row.clone()).await.unwrap();
    }
    let query = serde_json::from_value(
        json!({"position":{"line":1,"character":20},"identifier":"total","dryRun":false}),
    )
    .unwrap();
    let mut out = Vec::new();
    let reply = exchange_files(
        stream.as_slice(),
        &mut out,
        recipe,
        &query,
        SOURCE,
        Some(("math.hpp", HEADER)),
        "both".into(),
    )
    .await;
    (reply.is_ok(), out)
}

#[tokio::test]
async fn r776_paired_clangd_verifies_one_source_translation_unit_definition_then_references_then_shutdown()
 {
    let (ok, written) = exchange_test(&frames(), Recipe::CppReferences).await;
    assert!(ok);
    assert!(!String::from_utf8_lossy(&written).contains("return 7"));
    let mut stream = Messages::new(written.as_slice());
    for method in [
        "initialize",
        "initialized",
        "textDocument/didOpen",
        "textDocument/definition",
        "textDocument/references",
        "textDocument/didClose",
        "shutdown",
        "exit",
    ] {
        let frame = stream.read().await.unwrap();
        assert_eq!(frame["method"], method);
        if method.starts_with("textDocument/") {
            assert_eq!(frame["params"]["textDocument"]["uri"], URI);
        }
        if method == "textDocument/references" {
            assert_eq!(frame["id"], 3);
            assert_eq!(
                frame["params"]["context"],
                json!({"includeDeclaration":true})
            );
        }
        if method == "shutdown" {
            assert_eq!(frame["id"], 4);
        }
    }
    let mut rows = frames();
    rows.remove(2);
    rows[2]["id"] = json!(3);
    assert!(exchange_test(&rows, Recipe::CppDefinition).await.0);
}

#[tokio::test]
async fn r776_paired_protocol_refuses_other_servers_mismatched_files_early_close_edits_and_reordered_ids()
 {
    for issue in 0..11 {
        let mut list = frames();
        match issue {
            0 => list[0]["result"]["capabilities"]["definitionProvider"] = json!(false),
            1 => list[0]["result"]["capabilities"]["referencesProvider"] = json!(false),
            2 => list[0]["result"]["capabilities"]["positionEncoding"] = json!("utf-8"),
            3 => list[0]["result"]["serverInfo"]["name"] = json!("mock"),
            4 => list[1]["result"] = json!([point(URI, 20)]),
            5 => list[2]["result"] = json!([point("file:///review/not-approved.h", 20)]),
            6 => list[2]["id"] = json!(2),
            7 => list[3]["id"] = json!(3),
            8 => list.insert(
                2,
                json!({"jsonrpc":"2.0","id":4,"method":"workspace/applyEdit","params":{}}),
            ),
            9 => {
                list.pop();
            }
            _ => list.push(json!({"jsonrpc":"2.0","id":5,"result":null})),
        }
        let (ok, written) = exchange_test(&list, Recipe::CppReferences).await;
        assert!(!ok, "{issue}");
        if issue == 4 {
            assert!(!String::from_utf8_lossy(&written).contains("textDocument/references"));
        }
    }
}

#[test]
fn r776_pair_frames_reject_even_escaped_duplicate_location_members() {
    assert!(unique::valid(br#"{"jsonrpc":"2.0","id":3,"result":[{"uri":"source","range":{"start":1}},null,false,true]}"#));
    for raw in [
        br#"{"id":1,"id":2}"#.as_slice(),
        br#"{"result":[{"uri":"first","\u0075ri":"second"}]}"#,
        br#"{"result":{"range":{"line":1,"line":1}}}"#,
    ] {
        assert!(!unique::valid(raw));
    }
}
