use super::*;

const COMMAND: &str = "item/commandExecution/requestApproval";

fn seed(s: &mut OrchestrationStore, epoch: i64) -> Fixture {
    let mut f = Fixture::seed_for(s, "Codex");
    f.origin.codex_turn = Some("native-turn".into());
    f.origin.claim.epoch = epoch;
    f.origin.claim.resumed = epoch > 1;
    let dispatch = &f.origin.claim.dispatch_id;
    s.conn
        .execute(
            "UPDATE dispatches SET epoch=?1 WHERE id=?2",
            params![epoch, dispatch],
        )
        .unwrap();
    s.conn.execute("INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,
       workspace_identity,context_generation,submission,foreground_state,liveness,updated_at)
       VALUES('sess-'||?1,?1,'codex','live','default',?2,'worktree',?3,'accepted','running','live',?4)",
       params![dispatch,f.origin.session,epoch,f.now]).unwrap();
    let label = if epoch == 1 {
        "turn-1".to_owned()
    } else {
        format!("resume-{epoch}")
    };
    s.record_reservation_turn_link(dispatch, &label, Some("native-turn"), None, f.now)
        .unwrap();
    s.record_reservation_request_link(
        dispatch,
        &label,
        Some("native-turn"),
        Some("native-turn"),
        None,
        f.now,
    )
    .unwrap();
    f
}

fn open_request(s: &mut OrchestrationStore, f: &Fixture) -> Result<Pending> {
    f.open_request(s,PendingPermission{
        key:PermissionKey{
            actor_generation:1,session_ref:f.origin.session.clone(),turn_ref:f.origin.codex_turn.clone(),
            tool_call_id:Some("private-item".into()),provider_request_id:"11".into()
        },
        raw_request_id:json!(11),tool_name:COMMAND.into(),
        tool_input:json!({"threadId":f.origin.session,"turnId":f.origin.codex_turn,"itemId":"private-item",
                         "command":"never-project"}),
    })
}

fn view(s: &OrchestrationStore) -> Value {
    let mut rows = s.list_tasks_json(None).unwrap();
    s.project_resident_permissions(&mut rows).unwrap();
    assert!(rows[0].get("acpResident").is_none());
    rows[0]["codexResident"].clone()
}

#[test]
fn r551_reconcile_and_live_delivery_compete_for_a_single_codex_receipt_in_each_epoch() {
    for (epoch, allow, recover) in [
        (1, true, true),
        (2, false, true),
        (3, true, false),
        (1, false, false),
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let f = seed(&mut s, epoch);
        let mut cursor = watch::Cursor::current(&s).unwrap();
        let item = open_request(&mut s, &f).unwrap();
        assert_eq!(view(&s)["waiting"], 1);
        let seq = f.decide(&mut s, &item, if allow { "allow" } else { "deny" });
        let rows = cursor.next(&s).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].seq, seq);
        assert_eq!(rows[0].id, item.id);
        assert_eq!(view(&s)["recorded"], 1);
        let first = if recover {
            Source::Ledger(seq)
        } else {
            Source::Live(allow)
        };
        let second = if recover {
            Source::Live(allow)
        } else {
            Source::Ledger(seq)
        };
        let sending = f.begin(&mut s, &item, first).unwrap();
        assert_eq!(sending.allow, allow);
        assert!(f.begin(&mut s, &item, second).is_err());
        sending
            .validate(&s, &f.origin, &item.id, &item.request, f.now + 2100)
            .unwrap();
        assert_eq!(view(&s)["uncertain"], 1);
        assert!(
            !s.atomic(|s| withdraw_codex(s, &f.origin.claim, &item.id, f.now + 2200))
                .unwrap()
        );
        s.atomic(|s| sending.finish(s, &f.origin, &item.id, true, f.now + 2400))
            .unwrap();
        assert!(cursor.next(&s).unwrap().is_empty());
        let status = view(&s);
        assert_eq!(status["written"], 1);
        assert_eq!(status["recovered"], u32::from(recover));
        for raw in [
            "private-item",
            "private-session",
            "native-turn",
            "never-project",
            "original-process",
        ] {
            assert!(!status.to_string().contains(raw));
        }
        let count: i64 = s
            .conn
            .query_row(
                "SELECT count(*) FROM events WHERE event_type='dispatch.codex_resident_permission'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 3);
    }
}

#[test]
fn r551_native_resolution_expires_unconsumed_open_and_signed_choices_without_synthesizing_success()
{
    for choice in [None, Some("allow"), Some("deny")] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let f = seed(&mut s, 1);
        let mut cursor = watch::Cursor::current(&s).unwrap();
        let item = open_request(&mut s, &f).unwrap();
        let decision = choice.map(|v| f.decide(&mut s, &item, v));
        assert!(
            s.atomic(|s| withdraw_codex(s, &f.origin.claim, &item.id, f.now + 200))
                .unwrap()
        );
        assert!(
            !s.atomic(|s| withdraw_codex(s, &f.origin.claim, &item.id, f.now + 201))
                .unwrap()
        );
        assert!(cursor.next(&s).unwrap().is_empty());
        assert_eq!(view(&s)["blocked"], 1);
        assert_eq!(view(&s)["written"], 0);
        if let Some(seq) = decision {
            assert!(f.begin(&mut s, &item, Source::Ledger(seq)).is_err());
        }
        let row: (String, bool) = s
            .conn
            .query_row(
                "SELECT state,consumed_at IS NULL FROM approvals WHERE id=?1",
                [&item.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(row, ("expired".into(), true));
    }
    let (mut s, f, p, _) = source();
    assert!(
        !s.atomic(|s| withdraw_codex(s, &f.origin.claim, &p.id, f.now + 200))
            .unwrap()
    );
    assert_eq!(f.projection(&s)["recorded"], 1);
}

#[test]
fn r551_a_fast_request_cannot_precede_the_codex_acceptance_or_rebind_to_a_different_wake() {
    for sql in [
        "DELETE FROM sessions",
        "UPDATE sessions SET provider='acp'",
        "UPDATE sessions SET context_generation=1",
        "UPDATE sessions SET submission='prepared'",
        "UPDATE sessions SET foreground_state='idle'",
        "DELETE FROM reservation_turn_links",
        "DELETE FROM reservation_request_links WHERE local_turn_id!=''",
        "UPDATE reservation_request_links SET local_turn_id='old' WHERE local_turn_id!=''",
        "UPDATE reservation_turn_links SET native_turn_id='other'",
        "UPDATE reservation_turn_links SET reservation_turn_id='turn-1'",
        "INSERT INTO reservation_request_links(dispatch_id,reservation_turn_id,native_turn_id,created_at_ms)
             SELECT dispatch_id,'turn-1',native_turn_id,1 FROM reservation_turn_links",
    ]{
        let mut s=OrchestrationStore::open_in_memory("g").unwrap();
        let f=seed(&mut s,2);
        s.conn.execute_batch(sql).unwrap();
        assert!(s.atomic(|s|open_request(s,&f)).is_err(),"{sql}");
        assert!(view(&s).is_null());
    }
}

#[test]
fn r551_a_stale_account_thread_or_ledger_link_fences_even_an_already_consumed_choice() {
    for sql in [
        "UPDATE sessions SET native_session_ref='changed'",
        "UPDATE sessions SET version='other'",
        "UPDATE reservation_turn_links SET created_at_ms=42",
        "UPDATE reservation_request_links SET created_at_ms=44",
        "UPDATE sessions SET liveness='lost'",
        "INSERT INTO settings(key,value_json,updated_at)SELECT 'provider.slot.v1.'||id,'null',42 FROM dispatches",
        "UPDATE approvals SET action_binding_json=json_set(action_binding_json,'$.acpResident',json_extract(action_binding_json,'$.codexResident'))",
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let f = seed(&mut s, 1);
        let p = open_request(&mut s, &f).unwrap();
        let seq = f.decide(&mut s, &p, "allow");
        let sending = f.begin(&mut s, &p, Source::Ledger(seq)).unwrap();
        s.conn.execute_batch(sql).unwrap();
        assert!(
            sending
                .validate(&s, &f.origin, &p.id, &p.request, f.now + 2100)
                .is_err(),
            "{sql}"
        );
        assert!(f.begin(&mut s, &p, Source::Ledger(seq)).is_err());
    }
}

#[test]
fn r551_request_type_method_and_physical_origin_must_survive_reconciliation() {
    for fault in [
        "type", "method", "turn", "item", "pipe", "provider", "agent", "args",
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let mut f = seed(&mut s, 1);
        let mut p = open_request(&mut s, &f).unwrap();
        let seq = f.decide(&mut s, &p, "deny");
        match fault {
            "type" => p.request.raw_request_id = json!("11"),
            "method" => p.request.tool_name = "item/fileChange/requestApproval".into(),
            "turn" => p.request.key.turn_ref = Some("retry".into()),
            "item" => p.request.key.tool_call_id = None,
            "pipe" => f.origin.physical = "a new connection".into(),
            "provider" => f.origin.codex_turn = None,
            "agent" => f.origin.agent = "ACP · Gemini".into(),
            _ => p.request.tool_input["command"] = json!("different"),
        }
        assert!(f.begin(&mut s, &p, Source::Ledger(seq)).is_err(), "{fault}");
        assert_eq!(view(&s)["recorded"], 1);
    }
}
