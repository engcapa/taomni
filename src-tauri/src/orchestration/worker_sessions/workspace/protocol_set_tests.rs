//! Bounded synthetic LSP frames. No process or service is contacted.
use super::*;
const SOURCE: &[u8] = b"#include \"bridge.hpp\"\nint main() { return total(); }\n";
fn headers() -> Vec<(String, Zeroizing<Vec<u8>>)> {
    [
        (
            "bridge.hpp",
            "#pragma once\n#include \"math.hpp\"\ninline int twice() { return total() * 2; }\n",
        ),
        (
            "math.hpp",
            "#pragma once\ninline int total() { return 7; }\n",
        ),
    ]
    .into_iter()
    .map(|(n, b)| (n.into(), Zeroizing::new(b.as_bytes().to_vec())))
    .collect()
}
fn point(file: &str, line: u32, n: u32) -> Value {
    json!({"uri":file,"range":{"start":{"line":line,"character":n},"end":{"line":line,"character":n+5}}})
}
fn frames() -> Vec<Value> {
    vec![
        json!({"jsonrpc":"2.0","id":1,"result":{"capabilities":{"definitionProvider":true,
            "referencesProvider":true,"positionEncoding":"utf-16"},
            "serverInfo":{"name":"clangd","version":"Ubuntu clangd version 18.1.3 linux"}}}),
        json!({"jsonrpc":"2.0","id":2,"result":[point("file:///review/math.hpp",1,11)]}),
        json!({"jsonrpc":"2.0","id":3,"result":[point(URI,1,20),point("file:///review/bridge.hpp",2,28)]}),
        json!({"jsonrpc":"2.0","id":4,"result":null}),
    ]
}
async fn exercise(rows: &[Value], recipe: Recipe, repeat: bool) -> (bool, Vec<u8>) {
    let mut bytes = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        if repeat && i == 1 {
            let raw = row.to_string().replacen("\"id\":2", "\"id\":2,\"id\":2", 1);
            assert_eq!(raw.matches("\"id\":2").count(), 2);
            bytes.extend_from_slice(
                format!("Content-Length: {}\r\n\r\n{raw}", raw.len()).as_bytes(),
            );
        } else {
            send(&mut bytes, row.clone()).await.unwrap();
        }
    }
    let q = serde_json::from_value(
        json!({"identifier":"total","dryRun":false,"position":{"line":1,"character":20}}),
    )
    .unwrap();
    let mut request = Vec::new();
    let answer = exchange_unit(
        bytes.as_slice(),
        &mut request,
        recipe,
        &q,
        SOURCE,
        Some(Headers::Tree(&headers())),
        "tree".into(),
    )
    .await;
    (answer.is_ok(), request)
}

#[tokio::test]
async fn r856_headers_exchange_opens_only_the_source_and_checks_one_definition_before_references() {
    assert_eq!(
        "inline int twice() { return total() * 2; }".find("total"),
        Some(28)
    );
    let (ok, out) = exercise(&frames(), Recipe::CppReferences, false).await;
    assert!(ok);
    let raw = String::from_utf8_lossy(&out);
    assert!(!raw.contains("return 7") && !raw.contains("math.hpp") && !raw.contains("twice()"));
    let mut protocol = Messages::new(out.as_slice());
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
        let body = protocol.read().await.unwrap();
        assert_eq!(body["method"], method);
        if method.starts_with("textDocument/") {
            assert_eq!(body["params"]["textDocument"]["uri"], URI);
        }
        match method {
            "textDocument/references" => assert_eq!(
                body["params"]["context"],
                json!({"includeDeclaration":true})
            ),
            "initialize" => assert_eq!(
                body["params"]["initializationOptions"]["fallbackFlags"],
                json!(["-std=c++17", "-nostdinc", "-nostdinc++", "-fno-modules"])
            ),
            "shutdown" => assert_eq!(body["id"], 4),
            _ => (),
        }
    }
    let mut def = frames();
    def.remove(2);
    def[2]["id"] = json!(3);
    let (ok, request) = exercise(&def, Recipe::CppDefinition, false).await;
    assert!(ok);
    assert!(!String::from_utf8_lossy(&request).contains("textDocument/references"));
}

#[tokio::test]
async fn r856_ambiguous_or_unselected_definitions_stop_before_any_reference_request() {
    for wrong in 0..7 {
        let mut rows = frames();
        match wrong {
            0 => rows[1]["result"][0]["uri"] = json!("file:///review/unselected.hpp"),
            1 => rows[1]["result"] = json!([point(URI, 1, 20)]),
            2 => {
                rows[1]["result"] = json!([
                    point("file:///review/math.hpp", 1, 11),
                    point("file:///review/bridge.hpp", 2, 28)
                ])
            }
            3 => rows[1]["result"][0]["range"]["end"]["character"] = json!(12),
            4 => rows[1]["result"] = json!([]),
            5 => rows[1]["id"] = json!(4),
            _ => (),
        }
        let (ok, out) = exercise(&rows, Recipe::CppReferences, wrong == 6).await;
        assert!(!ok, "{wrong}");
        assert!(!String::from_utf8_lossy(&out).contains("textDocument/references"));
    }
}

#[tokio::test]
async fn r856_headers_protocol_rejects_wrong_server_extra_frames_edits_aliases_and_wrong_replies() {
    for wrong in 0..10 {
        let mut rows = frames();
        match wrong {
            0 => rows[0]["result"]["capabilities"]["positionEncoding"] = json!("utf-8"),
            1 => rows[0]["result"]["capabilities"]["referencesProvider"] = json!(false),
            2 => rows[0]["result"]["serverInfo"]["version"] = json!("Ubuntu clangd version 17.0.1"),
            3 => rows[2]["result"][1]["uri"] = json!("file:///review/%62ridge.hpp"),
            4 => rows[2]["result"][1]["edits"] = json!([]),
            5 => rows.push(json!({"jsonrpc":"2.0","id":5,"result":null})),
            6 => rows[3]["result"] = json!(true),
            7 => {
                rows[2] = json!({"jsonrpc":"2.0","id":3,"method":"workspace/applyEdit","params":{}})
            }
            8 => rows[2]["result"] = json!([point("file:///review/bridge.hpp", 2, 28)]),
            _ => {
                rows.pop();
            }
        }
        assert!(
            !exercise(&rows, Recipe::CppReferences, false).await.0,
            "{wrong}"
        );
    }
}
