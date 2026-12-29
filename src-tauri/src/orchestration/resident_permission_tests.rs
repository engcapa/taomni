//! Real SQLite approvals and broadcasts. No transport, process or real
//! provider is involved here. The actual pipe has a separate hosted case.
use super::*;
use crate::orchestration::{
    approval::ApprovalDecisionInput,
    contract::{AuthenticatedPrincipal, CreateRunParams, CreateTaskParams},
};

struct Fixture {
    origin: record::Origin,
    now: i64,
}
struct Pending {
    request: PendingPermission,
    id: String,
    hash: String,
}

impl Fixture {
    fn seed(s: &mut OrchestrationStore) -> Self {
        Self::seed_for(s, "ACP · Gemini")
    }
    fn seed_for(s: &mut OrchestrationStore, agent: &str) -> Self {
        let now = now_ms();
        let (run, _) = s
            .create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: "example".into(),
                    base_ref: "main".into(),
                    objective: "check".into(),
                    lead_agent: agent.into(),
                    policy_ref: None,
                },
                now,
            )
            .unwrap();
        s.create_task(
            &CreateTaskParams {
                run_id: run,
                title: "test".into(),
                agent_id: agent.into(),
                parent_task_id: None,
                depends_on: vec![],
                branch: None,
                requested_scope: vec!["worktree:read".into()],
                spec: json!({"planOnly":false,"approvedBy":"desktop-human","approvedAtMs":now}),
            },
            now,
        )
        .unwrap();
        let claim = s.claim_next(now).unwrap().unwrap();
        s.mark_dispatch_active(&claim.dispatch_id, now).unwrap();
        Self {
            origin: record::Origin {
                claim,
                agent: agent.into(),
                session: "private-session".into(),
                physical: "original-process".into(),
                accepted_turn: None,
                instance: "writer".into(),
                vault: 4,
                cli: [1; 32],
                delegate: None,
            },
            now,
        }
    }
    fn open(&self, s: &mut OrchestrationStore, request_no: i64) -> Result<Pending> {
        let request = PendingPermission {
            key: PermissionKey {
                actor_generation: 1,
                provider_request_id: request_no.to_string(),
                session_ref: self.origin.session.clone(),
                turn_ref: Some("acp-3".into()),
                tool_call_id: Some(format!("call-{request_no}")),
            },
            raw_request_id: json!(request_no),
            tool_name: "Read".into(),
            tool_input: json!({"private":"never-project","sessionId":self.origin.session,
                "toolCall":{"toolCallId":format!("call-{request_no}")}}),
        };
        self.open_request(s, request)
    }
    fn open_request(
        &self,
        s: &mut OrchestrationStore,
        request: PendingPermission,
    ) -> Result<Pending> {
        let c = &self.origin.claim;
        let plan = OperationPlan {
            run_id: c.run_id.clone(),
            task_id: c.task_id.clone(),
            dispatch_id: c.dispatch_id.clone(),
            target_id: request.tool_name.clone(),
            command: format!("provider.{}", request.tool_name),
            canonical_args: provider_permission_args(&request),
            person_only: false,
            owner_label: "main".into(),
            preview: json!({"summary":request.tool_name,"branch":"main"}),
            expires_at_ms: Some(self.now + 60_000),
        };
        let (id, hash, _) = s.create_approval(&plan, self.now)?;
        record::attach(s, &self.origin, &id, &plan, self.now)?;
        Ok(Pending { request, id, hash })
    }
    fn decide(&self, s: &mut OrchestrationStore, item: &Pending, choice: &str) -> i64 {
        let input = ApprovalDecisionInput {
            approval_id: item.id.clone(),
            preview_hash: item.hash.clone(),
            expected_revision: 1,
            expected_owner_label: "main".into(),
            decision: choice.into(),
            reason: None,
        };
        i64::try_from(
            s.decide_approval(
                &AuthenticatedPrincipal::desktop_human("main", self.now),
                &input,
                self.now + 1,
            )
            .unwrap()
            .1,
        )
        .unwrap()
    }
    fn begin(
        &self,
        s: &mut OrchestrationStore,
        item: &Pending,
        source: Source,
    ) -> Result<record::Sending> {
        s.atomic(|store| {
            record::begin(
                store,
                &self.origin,
                &item.id,
                &item.request,
                source,
                self.now + 2000,
            )
        })
    }
    fn projection(&self, s: &OrchestrationStore) -> Value {
        let mut rows = s.list_tasks_json(None).unwrap();
        s.project_resident_permissions(&mut rows).unwrap();
        rows[0]["acpResident"].clone()
    }
}

fn accepted_fixture(
    s: &mut OrchestrationStore,
    epoch: i64,
    agent: &str,
    provider: &str,
) -> Fixture {
    let mut f = Fixture::seed_for(s, agent);
    f.origin.accepted_turn = Some("native-turn".into());
    f.origin.claim.epoch = epoch;
    f.origin.claim.resumed = epoch > 1;
    let dispatch = &f.origin.claim.dispatch_id;
    s.conn
        .execute(
            "UPDATE dispatches SET epoch=?1 WHERE id=?2",
            params![epoch, dispatch],
        )
        .unwrap();
    s.conn
        .execute(
            "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,
       workspace_identity,context_generation,submission,foreground_state,liveness,updated_at)
       VALUES('sess-'||?1,?1,?5,'live','default',?2,'worktree',?3,'accepted','running','live',?4)",
            params![dispatch, f.origin.session, epoch, f.now, provider],
        )
        .unwrap();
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

fn source() -> (OrchestrationStore, Fixture, Pending, i64) {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let f = Fixture::seed(&mut s);
    let item = f.open(&mut s, 7).unwrap();
    let seq = f.decide(&mut s, &item, "allow");
    (s, f, item, seq)
}

#[test]
fn r501_recorded_consent_is_distinct_from_delivery_and_from_provider_execution() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let f = Fixture::seed(&mut s);
    let item = f.open(&mut s, 7).unwrap();
    assert_eq!(f.projection(&s)["waiting"], 1);
    let seq = f.decide(&mut s, &item, "allow");
    let pending = f.projection(&s);
    assert_eq!(pending["recorded"], 1);
    assert_eq!(pending["generation"], "g");
    assert_eq!(pending["taskId"], f.origin.claim.task_id);
    assert_eq!(pending["runId"], f.origin.claim.run_id);
    assert_eq!(pending["dispatchId"], f.origin.claim.dispatch_id);
    assert_eq!(pending["attempt"], f.origin.claim.attempt_seq);
    assert_eq!(pending["written"], 0);
    assert_eq!(
        s.conn
            .query_row("SELECT count(*) FROM sessions", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    let sending = f.begin(&mut s, &item, Source::Ledger(seq)).unwrap();
    assert!(sending.allow);
    assert_eq!(f.projection(&s)["uncertain"], 1);
    sending
        .validate(&s, &f.origin, &item.id, &item.request, f.now + 2100)
        .unwrap();
    assert!(f.begin(&mut s, &item, Source::Live(true)).is_err());
    s.atomic(|s| sending.finish(s, &f.origin, &item.id, true, f.now + 2200))
        .unwrap();
    let current = f.projection(&s);
    assert_eq!(current["written"], 1);
    assert_eq!(current["recovered"], 1);
    assert_eq!(current["uncertain"], 0);
    assert!(f.begin(&mut s, &item, Source::Ledger(seq)).is_err());
    assert!(
        s.atomic(|s| sending.finish(s, &f.origin, &item.id, false, f.now + 2300))
            .is_err()
    );
    assert_eq!(f.projection(&s), current);
    assert_eq!(s.active_slot_count().unwrap(), 1);
    for (label, private) in [("other", true), ("main", false)] {
        let snapshot = s
            .build_snapshot_for_window("other".into(), label, private)
            .unwrap();
        assert!(snapshot.tasks[0].get("acpResident").is_none());
    }
    let snapshot = s
        .build_snapshot_for_window("main".into(), "main", true)
        .unwrap();
    assert_eq!(snapshot.tasks[0]["acpResident"], current);
    let raw: String = s
        .conn
        .query_row("SELECT action_binding_json FROM approvals", [], |r| {
            r.get(0)
        })
        .unwrap();
    let events = s.events_since("g", 0, 100).unwrap();
    let receipts: Vec<_> = events
        .iter()
        .filter(|e| e.event_type == "dispatch.acp_resident_permission")
        .collect();
    assert_eq!(receipts.len(), 3);
    for event in receipts {
        assert!(crate::orchestration::gates::is_main_only_event(event));
        for private in [
            "original-process",
            "never-project",
            "private-session",
            "call-7",
            "acp-3",
        ] {
            assert!(!event.projection.to_string().contains(private));
            assert!(!current.to_string().contains(private));
            assert!(!raw.contains(private));
        }
    }
}

#[test]
fn r501_original_stream_and_catch_up_compete_for_one_claim_in_both_directions() {
    for choice in ["deny", "denied", "allow", "allowed"] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let f = Fixture::seed(&mut s);
        let item = f.open(&mut s, 3).unwrap();
        let seq = f.decide(&mut s, &item, choice);
        let allow = choice.starts_with("allow");
        assert!(f.begin(&mut s, &item, Source::Live(!allow)).is_err());
        assert!(f.begin(&mut s, &item, Source::Ledger(seq + 1)).is_err());
        let pending = f.begin(&mut s, &item, Source::Live(allow)).unwrap();
        assert_eq!(pending.allow, allow);
        assert!(f.begin(&mut s, &item, Source::Ledger(seq)).is_err());
        pending
            .validate(&s, &f.origin, &item.id, &item.request, f.now + 2001)
            .unwrap();
        s.atomic(|s| pending.finish(s, &f.origin, &item.id, true, f.now + 2100))
            .unwrap();
        assert_eq!(f.projection(&s)["recovered"], 0);
    }
}

#[test]
fn r501_a_late_duplicate_cannot_block_or_replace_the_winning_writer_receipt() {
    let (mut s, f, p, seq) = source();
    let sending = f.begin(&mut s, &p, Source::Ledger(seq)).unwrap();
    // A later notification can reach the supervisor while the first
    // writer is still waiting on its original pipe.
    assert!(f.begin(&mut s, &p, Source::Live(true)).is_err());
    s.atomic(|s| record::block(s, &f.origin.claim, &p.id, f.now + 2100))
        .unwrap();
    assert_eq!(f.projection(&s)["uncertain"], 1);
    sending
        .validate(&s, &f.origin, &p.id, &p.request, f.now + 2200)
        .unwrap();
    s.atomic(|s| sending.finish(s, &f.origin, &p.id, true, f.now + 2300))
        .unwrap();
    s.atomic(|s| record::block(s, &f.origin.claim, &p.id, f.now + 2400))
        .unwrap();
    assert!(f.begin(&mut s, &p, Source::Ledger(seq)).is_err());
    let current = f.projection(&s);
    assert_eq!(current["written"], 1);
    assert_eq!(current["recovered"], 1);
    assert_eq!(current["blocked"], 0);
    assert_eq!(current["uncertain"], 0);
}

#[test]
fn r501_a_missing_or_negative_pipe_receipt_is_never_replayed_as_a_fresh_decision() {
    for status in ["missing", "writeFailed", "commitFailed"] {
        let (mut s, f, p, seq) = source();
        let sending = f.begin(&mut s, &p, Source::Ledger(seq)).unwrap();
        match status {
            "writeFailed" => s
                .atomic(|s| sending.finish(s, &f.origin, &p.id, false, f.now + 2100))
                .unwrap(),
            "commitFailed" => {
                s.conn.execute_batch("CREATE TEMP TRIGGER reject_event BEFORE INSERT ON events
                WHEN NEW.event_type='dispatch.acp_resident_permission' BEGIN SELECT RAISE(ABORT,'stop'); END;").unwrap();
                assert!(
                    s.atomic(|s| sending.finish(s, &f.origin, &p.id, true, f.now + 2100))
                        .is_err()
                );
            }
            _ => {}
        }
        assert!(f.begin(&mut s, &p, Source::Live(true)).is_err());
        assert!(f.begin(&mut s, &p, Source::Ledger(seq)).is_err());
        let note = f.projection(&s);
        assert_eq!(note["written"], 0);
        assert_eq!(note["recovered"], 0);
        assert_eq!(note["uncertain"], 1);
    }
}

#[test]
fn r501_original_process_vault_login_and_native_identity_cannot_be_rebound() {
    let (mut s, mut f, mut p, seq) = source();
    let initial = f.origin.clone();
    let before = p.request.clone();
    for fault in [
        "actor",
        "instance",
        "vault",
        "agent",
        "session",
        "epoch",
        "attempt",
        "token",
        "delegate",
        "request",
        "turn",
        "tool",
        "input",
        "rawType",
        "generation",
    ] {
        f.origin = initial.clone();
        p.request = before.clone();
        match fault {
            "actor" => f.origin.physical = "other".into(),
            "instance" => f.origin.instance = "other".into(),
            "vault" => f.origin.vault += 1,
            "agent" => f.origin.agent = "Codex".into(),
            "session" => f.origin.session = "other".into(),
            "epoch" => f.origin.claim.epoch += 1,
            "attempt" => f.origin.claim.attempt_seq += 1,
            "token" => f.origin.cli[0] = 99,
            "delegate" => f.origin.delegate = Some([8; 32]),
            "request" => p.request.raw_request_id = json!(99),
            "rawType" => p.request.raw_request_id = json!("7"),
            "turn" => p.request.key.turn_ref = Some("acp-9".into()),
            "tool" => p.request.key.tool_call_id = Some("other".into()),
            "input" => p.request.tool_input["private"] = json!("different"),
            "generation" => p.request.key.actor_generation += 1,
            _ => unreachable!(),
        }
        assert!(f.begin(&mut s, &p, Source::Ledger(seq)).is_err(), "{fault}");
    }
    f.origin = initial;
    p.request = before;
    assert!(f.begin(&mut s, &p, Source::Ledger(seq)).is_ok());
}

#[test]
fn r501_corrupt_decisions_expiry_transfer_and_cancellation_cannot_reach_the_pipe() {
    for sql in [
        "UPDATE approvals SET expires_at=1",
        "UPDATE approvals SET owner_label='other'",
        "UPDATE approvals SET owner_revision=2,version=3",
        "UPDATE approvals SET principal_ref='mobile:alternate'",
        "UPDATE approvals SET action_binding_json=json_set(action_binding_json,'$.argsHash','forged')",
        "UPDATE approvals SET preview_json='{}'",
        "UPDATE approvals SET decision='deny'",
        "UPDATE approvals SET consumed_at=42",
        "UPDATE approvals SET request_binding='other'",
        "UPDATE tasks SET spec_json='{}'",
        "UPDATE tasks SET requested_scope_json='[]'",
        "UPDATE dispatches SET slot_held=0",
        "UPDATE dispatches SET state='stopping'",
        "UPDATE grants SET expires_at=1",
        "DELETE FROM events WHERE event_type='approval.decided'",
        "UPDATE events SET projection_json='{}' WHERE event_type='approval.decided'",
        "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
         SELECT generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events WHERE event_type='approval.decided'",
    ] {
        let (mut s,f,p,seq)=source();
        s.conn.execute_batch(sql).unwrap();
        assert!(f.begin(&mut s,&p,Source::Ledger(seq)).is_err(),"{sql}");
        assert_eq!(f.projection(&s)["written"],0);
    }
}

#[test]
fn r501_expired_or_replaced_after_commit_is_checked_again_at_writer_admission() {
    for sql in [
        "UPDATE grants SET expires_at=1",
        "UPDATE dispatches SET state='stopping'",
        "UPDATE approvals SET consumed_at=NULL",
        "UPDATE approvals SET principal_ref='other'",
        "UPDATE approvals SET owner_label='other'",
        "UPDATE approvals SET owner_revision=2",
        "UPDATE approvals SET action_binding_json='{}'",
        "UPDATE approvals SET preview_hash='wrong'",
        "UPDATE events SET revision=revision+1 WHERE event_type='approval.decided'",
    ] {
        let (mut s, f, p, seq) = source();
        let sending = f.begin(&mut s, &p, Source::Ledger(seq)).unwrap();
        assert!(
            sending
                .validate(&s, &f.origin, &p.id, &p.request, f.now + 60_000)
                .is_err()
        );
        s.conn.execute_batch(sql).unwrap();
        assert!(
            sending
                .validate(&s, &f.origin, &p.id, &p.request, f.now + 2001)
                .is_err(),
            "{sql}"
        );
        assert!(f.begin(&mut s, &p, Source::Live(true)).is_err());
    }
}

#[test]
fn r501_explicit_block_and_a_failed_claim_are_not_delivery_receipts() {
    let (mut s, f, p, seq) = source();
    s.conn.execute_batch("CREATE TEMP TRIGGER reject_start BEFORE INSERT ON events
        WHEN NEW.event_type='dispatch.acp_resident_permission' BEGIN SELECT RAISE(ABORT,'stop'); END;").unwrap();
    assert!(f.begin(&mut s, &p, Source::Ledger(seq)).is_err());
    assert_eq!(f.projection(&s)["recorded"], 1);
    s.conn.execute_batch("DROP TRIGGER reject_start").unwrap();
    s.atomic(|s| record::block(s, &f.origin.claim, &p.id, f.now + 2100))
        .unwrap();
    assert_eq!(f.projection(&s)["blocked"], 1);
    assert!(f.begin(&mut s, &p, Source::Live(true)).is_err());
}

#[test]
fn r501_resident_follow_up_stays_on_the_original_committed_session_and_epoch() {
    for fault in [
        "DELETE FROM sessions",
        "UPDATE sessions SET version='other'",
        "UPDATE sessions SET context_generation=0",
        "UPDATE sessions SET liveness='lost'",
        "UPDATE sessions SET profile_ref='other'",
        "UPDATE sessions SET last_confirmed_turn='other'",
        "UPDATE sessions SET native_session_ref='other'",
        "UPDATE sessions SET foreground_state='reconnecting'",
        "UPDATE dispatches SET epoch=3",
        "UPDATE sessions SET submission='prepared'",
        "",
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let mut f = Fixture::seed(&mut s);
        let old = f.open(&mut s, 1).unwrap();
        let old_seq = f.decide(&mut s, &old, "allow");
        f.origin.claim.epoch = 2;
        f.origin.claim.resumed = true;
        s.conn
            .execute_batch("UPDATE dispatches SET epoch=2")
            .unwrap();
        s.conn.execute(
            "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,
             workspace_identity,context_generation,submission,foreground_state,last_confirmed_turn,updated_at)
             VALUES('sess-'||?1,?1,'acp','live','default',?2,'worktree',1,'accepted','idle','acp-2',?3)",
             params![f.origin.claim.dispatch_id,f.origin.session,f.now]
        ).unwrap();
        assert!(f.begin(&mut s, &old, Source::Ledger(old_seq)).is_err());
        let p = f.open(&mut s, 2).unwrap();
        let seq = f.decide(&mut s, &p, "deny");
        if !fault.is_empty() {
            s.conn.execute_batch(fault).unwrap();
            assert!(f.begin(&mut s, &p, Source::Ledger(seq)).is_err(), "{fault}");
        } else {
            let done = f.begin(&mut s, &p, Source::Ledger(seq)).unwrap();
            assert!(!done.allow);
            done.validate(&s, &f.origin, &p.id, &p.request, f.now + 2100)
                .unwrap();
        }
    }
}

#[path = "resident_watch_tests.rs"]
mod watch_tests;

#[path = "resident_claude_tests.rs"]
mod claude;
#[path = "resident_codex_tests.rs"]
mod codex;
