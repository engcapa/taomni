use super::*;

fn seed(s: &mut OrchestrationStore, epoch: i64) -> Fixture {
    accepted_fixture(s, epoch, "Claude Code", "claude-code")
}

fn request(f: &Fixture, id: &str) -> PendingPermission {
    PendingPermission {
        key: PermissionKey {
            actor_generation: 1,
            session_ref: f.origin.session.clone(),
            turn_ref: f.origin.accepted_turn.clone(),
            provider_request_id: id.into(),
            tool_call_id: Some(format!("private-tool-{id}")),
        },
        raw_request_id: json!(id),
        tool_name: "Read".into(),
        tool_input: json!({"file_path":"never-project","offset":11,"limit":21}),
    }
}

fn view(s: &OrchestrationStore) -> Value {
    let mut rows = s.list_tasks_json(None).unwrap();
    s.project_resident_permissions(&mut rows).unwrap();
    assert!(rows[0].get("acpResident").is_none() && rows[0].get("codexResident").is_none());
    rows[0]["claudeResident"].clone()
}

#[test]
fn r561_decision_recovery_and_live_delivery_compete_for_one_claude_receipt() {
    for (epoch, recover, allow) in [
        (1, true, true),
        (1, false, false),
        (2, true, false),
        (3, false, true),
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let f = seed(&mut s, epoch);
        let mut cursor = watch::Cursor::current(&s).unwrap();
        let item = f.open_request(&mut s, request(&f, "7")).unwrap();
        assert_eq!(view(&s)["waiting"], 1);
        let seq = f.decide(&mut s, &item, if allow { "allow" } else { "deny" });
        assert_eq!(view(&s)["recorded"], 1);
        let changes = cursor.next(&s).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].id, item.id);
        assert_eq!(changes[0].seq, seq);
        let (first, next) = if recover {
            (Source::Ledger(seq), Source::Live(allow))
        } else {
            (Source::Live(allow), Source::Ledger(seq))
        };
        let send = f.begin(&mut s, &item, first).unwrap();
        assert_eq!(send.allow, allow);
        assert!(f.begin(&mut s, &item, next).is_err());
        send.validate(&s, &f.origin, &item.id, &item.request, f.now + 2200)
            .unwrap();
        assert_eq!(view(&s)["uncertain"], 1);
        s.atomic(|s| send.finish(s, &f.origin, &item.id, true, f.now + 2400))
            .unwrap();
        let status = view(&s);
        assert_eq!(status["written"], 1);
        assert_eq!(status["recovered"], u32::from(recover));
        assert_eq!(status["uncertain"], 0);
        assert!(cursor.next(&s).unwrap().is_empty());
        for marker in [
            "private-tool",
            "native-turn",
            "never-project",
            "original-process",
            "private-session",
        ] {
            assert!(!status.to_string().contains(marker));
        }
        let count:i64=s.conn.query_row("SELECT count(*) FROM events WHERE event_type='dispatch.claude_resident_permission'",[],|r|r.get(0)).unwrap();
        assert_eq!(count, 3);
    }
}

#[test]
fn r561_peer_cancellation_expires_only_the_unconsumed_claude_decision() {
    for choice in [None, Some("allow"), Some("deny")] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let f = seed(&mut s, 1);
        let mut cursor = watch::Cursor::current(&s).unwrap();
        let item = f.open_request(&mut s, request(&f, "7")).unwrap();
        let seq = choice.map(|choice| f.decide(&mut s, &item, choice));
        assert!(
            !s.atomic(|s| withdraw(s, &f.origin.claim, &item.id, f.now + 50, false))
                .unwrap()
        );
        assert!(
            s.atomic(|s| withdraw(s, &f.origin.claim, &item.id, f.now + 100, true))
                .unwrap()
        );
        assert!(
            !s.atomic(|s| withdraw(s, &f.origin.claim, &item.id, f.now + 150, true))
                .unwrap()
        );
        assert!(cursor.next(&s).unwrap().is_empty());
        if let Some(seq) = seq {
            assert!(f.begin(&mut s, &item, Source::Ledger(seq)).is_err());
        }
        assert_eq!(view(&s)["blocked"], 1);
        assert_eq!(view(&s)["written"], 0);
        let expired:bool=s.conn.query_row("SELECT state='expired' AND consumed_at IS NULL AND canonical_args_json IS NULL FROM approvals WHERE id=?1", [&item.id],|r|r.get(0)).unwrap();
        assert!(expired);
    }
}

#[test]
fn r561_cancellation_after_consumption_keeps_an_uncertain_receipt_and_never_reopens_the_call() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let f = seed(&mut s, 1);
    let item = f.open_request(&mut s, request(&f, "x")).unwrap();
    let seq = f.decide(&mut s, &item, "allow");
    let send = f.begin(&mut s, &item, Source::Ledger(seq)).unwrap();
    assert!(
        !s.atomic(|s| withdraw(s, &f.origin.claim, &item.id, f.now + 2100, true))
            .unwrap()
    );
    s.atomic(|s| send.finish(s, &f.origin, &item.id, false, f.now + 2200))
        .unwrap();
    assert!(f.begin(&mut s, &item, Source::Ledger(seq)).is_err());
    assert!(f.begin(&mut s, &item, Source::Live(true)).is_err());
    assert_eq!(view(&s)["uncertain"], 1);
    assert_eq!(view(&s)["written"], 0);
}

#[test]
fn r561_a_new_claude_approval_requires_its_exact_session_turn_and_original_control_message() {
    for fault in [
        "session", "turn", "epoch", "provider", "replay", "id", "item", "input", "tool", "thread",
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let f = seed(&mut s, 2);
        let mut p = request(&f, "7");
        match fault {
            "session" => p.key.session_ref = "other".into(),
            "turn" => p.key.turn_ref = Some("retry".into()),
            "id" => p.raw_request_id = json!(7),
            "item" => p.key.tool_call_id = None,
            "input" => p.tool_input = Value::Null,
            "tool" => p.tool_name = "unknown".into(),
            other => {
                let statement = match other {
                    "epoch" => "UPDATE sessions SET context_generation=1",
                    "provider" => "UPDATE sessions SET provider='codex'",
                    "replay" => "DELETE FROM reservation_request_links WHERE local_turn_id!=''",
                    _ => "UPDATE sessions SET native_session_ref='another'",
                };
                assert_ne!(s.conn.execute(statement, []).unwrap(), 0);
            }
        }
        assert!(s.atomic(|s| f.open_request(s, p)).is_err(), "{fault}");
        assert!(view(&s).is_null(), "{fault}");
    }
}

#[test]
fn r561_a_replaced_actor_origin_or_provider_marker_cannot_inherit_the_original_choice() {
    for fault in [
        "connection",
        "input",
        "method",
        "id",
        "provider",
        "foreign",
        "mixed",
        "session",
        "turn",
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let mut f = seed(&mut s, 1);
        let mut item = f.open_request(&mut s, request(&f, "7")).unwrap();
        let seq = f.decide(&mut s, &item, "deny");
        match fault {
            "connection" => f.origin.physical = "other".into(),
            "input" => item.request.tool_input["limit"] = json!(22),
            "method" => item.request.tool_name = "Write".into(),
            "id" => item.request.raw_request_id = json!(7),
            "provider" => f.origin.agent = "Codex".into(),
            "session" => item.request.key.session_ref = "other".into(),
            "turn" => item.request.key.turn_ref = None,
            other => {
                let update = if other == "mixed" {
                    "UPDATE approvals SET action_binding_json=json_set(action_binding_json,'$.codexResident',json_extract(action_binding_json,'$.claudeResident'))"
                } else {
                    "UPDATE approvals SET action_binding_json=json_remove(json_set(action_binding_json,'$.acpResident',json_extract(action_binding_json,'$.claudeResident')),'$.claudeResident')"
                };
                assert_eq!(s.conn.execute(update, []).unwrap(), 1);
                assert!(view(&s).is_null());
            }
        }
        assert!(
            f.begin(&mut s, &item, Source::Ledger(seq)).is_err(),
            "{fault}"
        );
    }
}
