use super::*;

const SOURCE: &[u8] = b"int total=1;\nint main(){ return total; }\n";
fn query() -> Query {
    serde_json::from_value(
        json!({"position":{"line":1,"character":19},"identifier":"total","dryRun":false}),
    )
    .unwrap()
}
fn init() -> Value {
    json!({"jsonrpc":"2.0","id":1,"result":{
        "capabilities":{"definitionProvider":true,"referencesProvider":true,"renameProvider":{"prepareProvider":true}},
        "serverInfo":{"name":"clangd","version":"Ubuntu clangd version 18.1.3 linux"},"offsetEncoding":"utf-16"
    }})
}
fn found() -> Value {
    json!({"jsonrpc":"2.0","id":2,"result":[{"uri":URI,"range":{
        "start":{"line":0,"character":4},"end":{"line":0,"character":9}
    }}]})
}
fn closed() -> Value {
    json!({"jsonrpc":"2.0","id":3,"result":null})
}

async fn conversation(rows: &[Value]) -> (bool, Vec<u8>) {
    let mut transcript = Vec::new();
    for row in rows {
        send(&mut transcript, row.clone()).await.unwrap();
    }
    let mut written = Vec::new();
    let reply = exchange(
        transcript.as_slice(),
        &mut written,
        Recipe::CppDefinition,
        &query(),
        SOURCE,
        "binding".into(),
    )
    .await;
    (reply.is_ok(), written)
}

#[tokio::test]
async fn r274_language_client_limits_messages_to_one_document_and_requires_a_clean_close() {
    let note = json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":URI,
        "diagnostics":[{"message":"not part of the answer"}]}});
    let (ok, written) = conversation(&[init(), note, found(), closed()]).await;
    assert!(ok);
    let mut messages = Messages::new(written.as_slice());
    for method in [
        "initialize",
        "initialized",
        "textDocument/didOpen",
        "textDocument/definition",
        "textDocument/didClose",
        "shutdown",
        "exit",
    ] {
        let frame = messages.read().await.unwrap();
        assert_eq!(frame["method"], method);
        assert!(!frame.to_string().contains("not part of the answer"));
        if method == "textDocument/didOpen" {
            assert_eq!(frame["params"]["textDocument"]["uri"], URI);
            assert_eq!(
                frame["params"]["textDocument"]["text"]
                    .as_str()
                    .unwrap()
                    .as_bytes(),
                SOURCE
            );
        }
        if method == "textDocument/definition" {
            assert_eq!(frame["params"]["position"]["character"], 19);
        }
    }
    assert!(messages.reader.fill_buf().await.unwrap().is_empty());
}

#[tokio::test]
async fn r274_unexpected_server_versions_capabilities_and_position_units_stop_before_source() {
    for (path, value) in [
        ("/serverInfo/name", json!("other")),
        ("/serverInfo/version", json!("clangd version 17.0")),
        ("/capabilities/definitionProvider", json!(false)),
        ("/offsetEncoding", json!("utf-8")),
    ] {
        let mut hello = init();
        *hello["result"].pointer_mut(path).unwrap() = value;
        let (ok, written) = conversation(&[hello, found(), closed()]).await;
        assert!(!ok);
        assert!(!String::from_utf8(written).unwrap().contains("didOpen"));
    }
}

#[tokio::test]
async fn r274_unexpected_server_requests_partial_messages_and_unbounded_replies_cannot_publish() {
    for transcript in [
        vec![init(), found()],
        vec![init(), found(), found(), closed()],
        vec![init(), found(), closed(), found()],
        vec![
            init(),
            json!({"jsonrpc":"2.0","method":"workspace/applyEdit","id":4,"params":{}}),
            found(),
            closed(),
        ],
        vec![
            init(),
            json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///home"}}),
            found(),
            closed(),
        ],
        vec![
            init(),
            json!({"jsonrpc":"2.0","id":2,"error":{"code":-32603}}),
            closed(),
        ],
        vec![
            init(),
            found(),
            json!({"jsonrpc":"2.0","id":3,"result":true}),
        ],
        vec![
            init(),
            json!({"jsonrpc":"2.0","id":2,"result":null,"extra":"unexpected"}),
            closed(),
        ],
    ] {
        assert!(!conversation(&transcript).await.0);
    }
    let mut many = vec![init()];
    many.extend(vec![
        json!({"jsonrpc":"2.0","method":"window/logMessage","params":{}});
        64
    ]);
    many.extend([found(), closed()]);
    assert!(!conversation(&many).await.0);
    for data in [
        "Content-Length: 262145\r\n\r\n",
        "Content-Length: 5\r\nContent-Length: 7\r\n\r\n{}",
        "Content-Length: 20\r\n\r\n{}",
        "Content-Length: 5\n\ntrue\n",
    ] {
        assert!(Messages::new(data.as_bytes()).read().await.is_err());
    }
}
