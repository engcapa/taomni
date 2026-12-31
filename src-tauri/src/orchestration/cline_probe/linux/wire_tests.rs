use super::*;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

fn pin() -> Pin {
    Pin::parse(
        &json!({
            "package":"@cline/cli-linux-x64","version":RELEASE,"agentName":"cline",
            "sha256":"a".repeat(64),"executable":"/opt/agent/cline"
        })
        .to_string(),
    )
    .unwrap()
}
fn welcome() -> Value {
    json!({"protocolVersion":1,"agentInfo":{"name":"cline","version":RELEASE},
        "agentCapabilities":{"loadSession":true},"authMethods":[]})
}
fn opened() -> Value {
    json!({"sessionId":"private-session-id","modes":{"currentModeId":"act","availableModes":[
        {"id":"act","name":"Act"},{"id":"plan","name":"Plan"}
    ]}})
}
fn plan_notice() -> Value {
    json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"private-session-id",
        "update":{"sessionUpdate":"current_mode_update","currentModeId":"plan"}}})
}

#[test]
fn r1196_cline_identity_and_protocol_pins_reject_ambiguous_downgrades() {
    assert!(hello(&pin(), &welcome()).unwrap());
    let mut absent = welcome();
    absent.as_object_mut().unwrap().remove("agentCapabilities");
    assert!(!hello(&pin(), &absent).unwrap());
    for (pointer, invalid, expected) in [
        ("/agentInfo/name", json!("agent"), Stage::IdentityMismatch),
        (
            "/agentInfo/version",
            json!("3.0.66"),
            Stage::IdentityMismatch,
        ),
        ("/agentInfo", json!(null), Stage::IdentityMismatch),
        ("/protocolVersion", json!(2), Stage::ProtocolMismatch),
        ("/protocolVersion", json!("1"), Stage::ProtocolMismatch),
        (
            "/agentCapabilities/loadSession",
            json!(1),
            Stage::ProtocolMismatch,
        ),
        ("/agentCapabilities", json!(false), Stage::ProtocolMismatch),
        (
            "/authMethods",
            json!({"token":"secret"}),
            Stage::ProtocolMismatch,
        ),
    ] {
        let mut value = welcome();
        *value.pointer_mut(pointer).unwrap() = invalid;
        assert_eq!(hello(&pin(), &value), Err(expected), "{pointer}");
    }
}

#[test]
fn r1196_cline_never_infers_plan_from_a_label_or_conflicting_capabilities() {
    assert_eq!(mode(&opened(), false), Ok(Some(Mode::NotRequested)));
    assert_eq!(mode(&opened(), true), Ok(None));
    assert_eq!(mode(&json!({}), true), Ok(Some(Mode::NotOffered)));
    let mut value = opened();
    value["modes"]["availableModes"][1]["id"] = json!("other");
    assert_eq!(mode(&value, true), Ok(Some(Mode::NotOffered)));
    value["modes"]["availableModes"][1]["id"] = json!("act");
    assert_eq!(mode(&value, true), Err(Stage::ProtocolMismatch));
    let mut value = opened();
    value["configOptions"] = json!([{"id":"mode","currentValue":"plan"}]);
    assert_eq!(mode(&value, true), Err(Stage::ProtocolMismatch));
    value["modes"]["currentModeId"] = json!("plan");
    assert_eq!(mode(&value, true), Ok(Some(Mode::AlreadyPlan)));
    value["configOptions"] =
        json!([{"id":"mode","currentValue":"plan"},{"id":"mode","currentValue":"plan"}]);
    assert_eq!(mode(&value, true), Err(Stage::ProtocolMismatch));
    let mut value = opened();
    value["modes"]["currentModeId"] = json!("orphan");
    assert_eq!(mode(&value, true), Err(Stage::ProtocolMismatch));
}

#[tokio::test]
async fn r1196_cline_denies_duplicate_json_cross_ids_permissions_and_unterminated_frames() {
    for bytes in [
        r#"{"jsonrpc":"2.0","id":"k","result":{"name":"x","nam\u0065":"y"}}"#,
        r#"{"jsonrpc":"2.0","id":"k","result":{},"error":{"code":-32000,"message":"auth"}}"#,
        r#"{"jsonrpc":"2.0","id":"k","method":"session/request_permission","params":{}}"#,
        r#"{"jsonrpc":"2.0","id":"k","method":"fs/read_text_file","params":{}}"#,
        r#"{"jsonrpc":"2.0","id":"K","result":{}}"#,
        r#"{"jsonrpc":"2.0","id":null,"result":{}}"#,
        r#"{"jsonrpc":"2.0","id":5,"result":{}}"#,
        r#"{"jsonrpc":"2.0","id":"k","result":null}"#,
        r#"{"jsonrpc":"2.0","id":"k","result":{},"method":"session/prompt"}"#,
        r#"{"jsonrpc":"1.0","id":"k","result":{}}"#,
        r#"{"jsonrpc":"2.0","id":"k","error":{"message":"auth"}}"#,
        r#"{"jsonrpc":"2.0","method":"session/update","params":{}}"#,
    ] {
        let frame = format!("{bytes}\n");
        assert!(
            Events::default()
                .reply(&mut frame.as_bytes(), Some("k"))
                .await
                .is_err()
        );
    }
    let good = r#"{"jsonrpc":"2.0","id":"k","result":{}}"#;
    assert!(
        Events::default()
            .reply(&mut good.as_bytes(), Some("k"))
            .await
            .is_err()
    );
    let long = format!("{good}{}\n", " ".repeat(MAX_LINE));
    assert!(
        Events::default()
            .reply(&mut long.as_bytes(), Some("k"))
            .await
            .is_err()
    );
    let trailing = format!("{good}\n");
    assert!(
        Events::default()
            .reply(&mut trailing.as_bytes(), None)
            .await
            .is_err()
    );
}

#[test]
fn r1196_cline_updates_must_target_the_original_mode_and_current_session_once() {
    let mut events = Events {
        session: Some("private-session-id".into()),
        switching: true,
        ..Default::default()
    };
    let mut other = plan_notice();
    other["params"]["sessionId"] = json!("different");
    assert!(events.notification(&other).is_err());
    let mut wrong = plan_notice();
    wrong["params"]["update"]["currentModeId"] = json!("act");
    assert!(events.notification(&wrong).is_err());
    assert!(events.notification(&plan_notice()).is_ok());
    assert!(events.confirmed);
    assert!(events.notification(&plan_notice()).is_err());
    let mut commands = plan_notice();
    commands["params"]["update"] = json!({"sessionUpdate":"available_commands_update",
        "availableCommands":[{"name":"private","description":"private"}]});
    for _ in events.seen..MAX_NOTIFICATIONS {
        assert!(events.notification(&commands).is_ok());
    }
    assert!(events.notification(&commands).is_err());
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    NoPlan,
    NotOffered,
    Already,
    Ack,
    Before,
    After,
    Refused,
    Contradiction,
    Auth,
    Deny,
    Replayed,
}
async fn read(stream: &mut BufReader<DuplexStream>, method: &str, params: Value) -> Value {
    let mut line = String::new();
    assert!(stream.read_line(&mut line).await.unwrap() > 0);
    let req: Value = serde_json::from_str(&line).unwrap();
    let id = req["id"].clone();
    assert!(Uuid::parse_str(id.as_str().unwrap()).is_ok());
    assert_eq!(
        req,
        json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
    );
    id
}
async fn write(stream: &mut BufReader<DuplexStream>, frame: Value) {
    stream
        .get_mut()
        .write_all(format!("{frame}\n").as_bytes())
        .await
        .unwrap();
}
async fn peer(socket: DuplexStream, flow: Flow) {
    let mut stream = BufReader::new(socket);
    let first = read(
        &mut stream,
        "initialize",
        json!({"protocolVersion":1,"clientCapabilities":{},
        "clientInfo":{"name":"taomni-orch","version":env!("CARGO_PKG_VERSION")}}),
    )
    .await;
    write(
        &mut stream,
        json!({"jsonrpc":"2.0","id":first,"result":welcome()}),
    )
    .await;
    let second = read(
        &mut stream,
        "session/new",
        json!({"cwd":"/workspace","mcpServers":[]}),
    )
    .await;
    assert_ne!(first, second);
    if matches!(flow, Flow::Auth | Flow::Deny) {
        let code = if flow == Flow::Auth { -32000 } else { -32603 };
        write(
            &mut stream,
            json!({"jsonrpc":"2.0","id":second,"error":{"code":code,
            "message":"private login required","data":"private URL"}}),
        )
        .await;
    } else {
        let mut session = opened();
        if flow == Flow::Already {
            session["modes"]["currentModeId"] = json!("plan");
        }
        if flow == Flow::NotOffered {
            session["modes"] = Value::Null;
        }
        let result = json!({"jsonrpc":"2.0","id":second,"result":session});
        write(&mut stream, result.clone()).await;
        if flow == Flow::Replayed {
            write(&mut stream, result).await;
        } else if !matches!(flow, Flow::NoPlan | Flow::NotOffered | Flow::Already) {
            let third = read(
                &mut stream,
                "session/set_mode",
                json!({"sessionId":"private-session-id","modeId":"plan"}),
            )
            .await;
            assert!(third != second && third != first);
            if matches!(flow, Flow::Before | Flow::Contradiction) {
                write(&mut stream, plan_notice()).await;
            }
            if matches!(flow, Flow::Refused | Flow::Contradiction) {
                write(
                    &mut stream,
                    json!({"jsonrpc":"2.0","id":third,"error":{"code":-1,"message":"denied"}}),
                )
                .await;
            } else {
                write(&mut stream, json!({"jsonrpc":"2.0","id":third,"result":{}})).await;
            }
            if flow == Flow::After {
                write(&mut stream, plan_notice()).await;
            }
        }
    }
    let mut tail = String::new();
    assert_eq!(
        stream.read_line(&mut tail).await.unwrap(),
        0,
        "unexpected extra request"
    );
}

async fn scripted(flow: Flow) -> Checked<Observation> {
    let (client, server) = tokio::io::duplex(8192);
    let (read, write) = tokio::io::split(client);
    let configured = pin();
    let probe = exchange(
        &configured,
        !matches!(flow, Flow::NoPlan | Flow::Replayed),
        write,
        BufReader::new(read),
        &|| true,
    );
    let (value, ()) = tokio::time::timeout(std::time::Duration::from_secs(2), async {
        tokio::join!(probe, peer(server, flow))
    })
    .await
    .unwrap();
    value
}

#[tokio::test]
async fn r1196_cline_authentication_and_failed_sessions_do_not_attempt_login_or_model_actions() {
    for (flow, stage) in [
        (Flow::Auth, Stage::AuthenticationRequired),
        (Flow::Deny, Stage::SessionDenied),
    ] {
        let result = scripted(flow).await.unwrap();
        assert_eq!(
            result,
            Observation {
                stage,
                load: Some(true),
                mode: None
            }
        );
    }
}

#[tokio::test]
async fn r1196_cline_respects_no_switch_and_requires_native_update_for_confirmed_mode() {
    for (flow, mode) in [
        (Flow::NoPlan, Mode::NotRequested),
        (Flow::NotOffered, Mode::NotOffered),
        (Flow::Already, Mode::AlreadyPlan),
        (Flow::Before, Mode::Confirmed),
        (Flow::After, Mode::Confirmed),
        (Flow::Ack, Mode::Acknowledged),
        (Flow::Refused, Mode::Refused),
    ] {
        let result = scripted(flow).await.unwrap();
        assert_eq!(
            result,
            Observation {
                stage: Stage::Opened,
                load: Some(true),
                mode: Some(mode)
            }
        );
    }
    for flow in [Flow::Contradiction, Flow::Replayed] {
        assert_eq!(scripted(flow).await, Err(Stage::ProtocolMismatch));
    }
}

#[tokio::test]
async fn r1196_cline_no_live_owner_means_no_bytes_even_for_initialize() {
    let mut bytes = Vec::new();
    let result = exchange(&pin(), false, &mut bytes, &b""[..], &|| false).await;
    assert_eq!(result, Err(Stage::ProtocolMismatch));
    assert!(bytes.is_empty());
}
