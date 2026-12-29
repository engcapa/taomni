use super::*;

fn waiting() -> (
    SharedAcp,
    PendingPermission,
    oneshot::Receiver<Result<Value, String>>,
) {
    let (tx, rx) = oneshot::channel();
    let tool = json!({
        "sessionId":"original",
        "toolCall":{"title":"Read","toolCallId":"call"},
        "options":[
            {"optionId":"allow_once","kind":"allow_always"},
            {"optionId":"ordinary","kind":"allow_once"},
            {"optionId":"no","kind":"reject_once"}
        ]
    });
    let options = Options::parse(&tool["options"]).unwrap();
    let request = PendingPermission {
        key: PermissionKey {
            actor_generation: 1,
            provider_request_id: "7".into(),
            session_ref: "original".into(),
            turn_ref: Some("acp-3".into()),
            tool_call_id: Some("call".into()),
        },
        raw_request_id: json!(7),
        tool_name: "Read".into(),
        tool_input: tool,
    };
    let state = SharedAcp {
        resident_identity: Some("unique".into()),
        v2: Default::default(),
        session_id: Some("original".into()),
        active_prompt: Some(3),
        capabilities: Some(
            negotiate_acp_capabilities(AcpProtocolVersion::V1, 1, false, false).unwrap(),
        ),
        pending_rpc: HashMap::from([(3, tx)]),
        pending_permissions: HashMap::from([(request.key.clone(), (request.clone(), options))]),
        source_seq: 2,
    };
    (state, request, rx)
}

#[test]
fn r501_live_resident_uses_exact_rpc_type_and_native_one_shot_options() {
    let (s, p, _rx) = waiting();
    let (stamp, options) = check(&s, 1, &p).unwrap();
    assert_eq!(stamp, "unique");
    for (allow, expected) in [(true, "ordinary"), (false, "no")] {
        let response: Value = serde_json::from_str(&answer(&p, options, allow).unwrap()).unwrap();
        assert_eq!(response["id"], 7);
        assert_eq!(response["result"]["outcome"]["optionId"], expected);
        assert!(response.get("method").is_none());
    }
    let deny = Options::parse(&json!([{"optionId":"only","kind":"allow_always"}])).unwrap();
    assert!(answer(&p, &deny, true).is_err());
    let cancelled: Value = serde_json::from_str(&answer(&p, &deny, false).unwrap()).unwrap();
    assert_eq!(cancelled["result"]["outcome"]["outcome"], "cancelled");
}

#[test]
fn r501_no_responder_after_eof_withdrawal_new_turn_or_protocol_change() {
    for change in [
        "noRpc", "closed", "revoked", "session", "turn", "actor", "request", "params", "empty",
        "load", "v2", "wrongKey", "fraction", "blank",
    ] {
        let (mut s, mut p, rx) = waiting();
        match change {
            "noRpc" => s.pending_rpc.clear(),
            "closed" => drop(rx),
            "revoked" => s.pending_permissions.clear(),
            "session" => s.session_id = Some("different".into()),
            "turn" => s.active_prompt = Some(4),
            "actor" => p.key.actor_generation = 2,
            "request" => p.raw_request_id = json!("7"),
            "wrongKey" | "fraction" | "blank" => {
                p.raw_request_id = match change {
                    "wrongKey" => json!("8"),
                    "fraction" => json!(7.25),
                    _ => json!(""),
                };
                s.pending_permissions.get_mut(&p.key).unwrap().0 = p.clone();
            }
            "params" => p.tool_input["toolCall"]["toolCallId"] = json!("second"),
            "empty" => s.resident_identity = None,
            "load" => {
                s.capabilities = Some(
                    negotiate_acp_capabilities(AcpProtocolVersion::V1, 1, true, false).unwrap(),
                )
            }
            "v2" => {
                s.capabilities = Some(
                    negotiate_acp_capabilities(AcpProtocolVersion::V2, 2, false, false).unwrap(),
                )
            }
            _ => unreachable!(),
        }
        assert!(check(&s, 1, &p).is_err(), "{change}");
    }
}
