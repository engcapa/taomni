//! Deterministic Spike invariant & protocol vector tests (delivery.md D1/D7, upstream.md O1–O4, T1–T2).

#[cfg(test)]
mod tests {
    use crate::orchestration::contract::{
        AckMailParams, AnswerQuestionParams, AskQuestionParams, AuthenticatedPrincipal,
        CreateRunParams, CreateTaskParams, ErrorCode, ORCHESTRATION_PROTOCOL_V1,
        OrchestrationRequest, SendMailParams, SubmissionState, WorkerDoneParams, WorkerOutcome,
    };
    use crate::orchestration::service::{OrchestrationService, WriterLease};
    use crate::orchestration::store::{LegacyThreadRecord, OrchestrationStore};
    use serde_json::json;

    fn make_run(store: &mut OrchestrationStore) -> String {
        let (run_id, _) = store
            .create_run(
                "human",
                &CreateRunParams {
                    project_id: "billing-api".into(),
                    base_ref: "main".into(),
                    objective: "Verify single-slot invariants".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                1_000,
            )
            .expect("create run");
        run_id
    }

    fn make_task(
        store: &mut OrchestrationStore,
        run_id: &str,
        title: &str,
        deps: Vec<String>,
    ) -> String {
        let (task_id, _, _) = store
            .create_task(
                &CreateTaskParams {
                    run_id: run_id.into(),
                    title: title.into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: deps,
                    spec: json!({}),
                    requested_scope: vec!["worktree:read".into()],
                    branch: None,
                },
                1_010,
            )
            .expect("create task");
        task_id
    }

    #[test]
    fn spike_invariants_single_slot_early_answer_rotation_and_cancel() {
        let mut store = OrchestrationStore::open_in_memory("gen-1").unwrap();
        store.set_max_concurrent_slots(1);
        let run_id = make_run(&mut store);
        let task_a = make_task(&mut store, &run_id, "Task A", vec![]);
        let task_b = make_task(&mut store, &run_id, "Task B", vec![]);
        let mut max_slots_observed = 0usize;

        // Claim A (slot 1/1).
        let disp_a = store.claim_next(1_100).unwrap().expect("claim A");
        assert_eq!(disp_a.task_id, task_a);
        store
            .mark_dispatch_active(&disp_a.dispatch_id, 1_110)
            .unwrap();
        max_slots_observed = max_slots_observed.max(store.active_slot_count().unwrap());
        assert_eq!(max_slots_observed, 1);

        // B cannot claim while A holds slot.
        assert!(store.claim_next(1_120).unwrap().is_none());

        // A asks question -> does NOT release slot (O3).
        let (qid, _) = store
            .ask_question(
                &AskQuestionParams {
                    dispatch_id: disp_a.dispatch_id.clone(),
                    question_id: Some("q-a-1".into()),
                    body: "Keep 24h window?".into(),
                    allowed_responders: vec!["human".into()],
                    deadline_ms: None,
                },
                1_130,
            )
            .unwrap();
        assert_eq!(store.active_slot_count().unwrap(), 1);

        // Early answer recorded before A reaches idle -> wake is pending_idle.
        let (ans, _) = store
            .answer_question(
                "human",
                &AnswerQuestionParams {
                    question_id: qid,
                    dispatch_id: disp_a.dispatch_id.clone(),
                    revision: "1".into(),
                    body: "Yes, keep 24h".into(),
                },
                1_140,
            )
            .unwrap();
        assert_eq!(ans["wake"], "pending_idle");
        assert_eq!(store.active_slot_count().unwrap(), 1);

        // A hits real provider idle -> releases slot & enqueues resume.
        let (enqueued, _) = store.on_provider_idle(&disp_a.dispatch_id, 1_150).unwrap();
        assert!(enqueued);
        assert_eq!(store.active_slot_count().unwrap(), 0);

        // B was already queued -> B claims slot first (§4.2 timeline).
        let disp_b = store.claim_next(1_160).unwrap().expect("claim B");
        assert_eq!(disp_b.task_id, task_b);
        assert!(!disp_b.resumed);
        store
            .mark_dispatch_active(&disp_b.dispatch_id, 1_170)
            .unwrap();
        max_slots_observed = max_slots_observed.max(store.active_slot_count().unwrap());
        assert_eq!(max_slots_observed, 1);

        // B completes -> releases slot -> A resumes.
        store
            .worker_done(
                &WorkerDoneParams {
                    task_id: task_b.clone(),
                    dispatch_id: disp_b.dispatch_id.clone(),
                    revision: "2".into(),
                    outcome: WorkerOutcome::Succeeded,
                    evidence_refs: vec![],
                },
                1_180,
            )
            .unwrap();
        store.confirm_stop(&disp_b.dispatch_id, 1_190).unwrap();
        assert_eq!(store.active_slot_count().unwrap(), 0);

        let resumed_a = store.claim_next(1_200).unwrap().expect("resume A");
        assert_eq!(resumed_a.dispatch_id, disp_a.dispatch_id);
        assert!(resumed_a.resumed);
        max_slots_observed = max_slots_observed.max(store.active_slot_count().unwrap());
        assert!(max_slots_observed <= 1);

        // Cancel A -> no further wake or resume.
        store.cancel_task(&task_a, 1_210).unwrap();
        store.confirm_stop(&disp_a.dispatch_id, 1_220).unwrap();
        assert!(store.claim_next(1_230).unwrap().is_none());
    }

    #[test]
    fn spike_invariants_duplicate_done_param_mismatch_and_dag_promotion() {
        let svc = OrchestrationService::open_in_memory("gen-2").unwrap();
        let human = AuthenticatedPrincipal::desktop_human("main", 1_000);
        let run_resp = svc.execute(
            &human,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: "req-run-1".into(),
                command: "run.create".into(),
                params: json!({
                    "projectId": "billing-api",
                    "baseRef": "main",
                    "objective": "DAG test",
                    "leadAgent": "Claude Code"
                }),
            },
        );
        assert!(run_resp.ok);
        let run_id = run_resp.result.unwrap()["runId"]
            .as_str()
            .unwrap()
            .to_string();

        // Same requestId with different params -> IDEMPOTENCY_PARAM_MISMATCH.
        let mismatch = svc.execute(
            &human,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: "req-run-1".into(),
                command: "run.create".into(),
                params: json!({
                    "projectId": "other-repo",
                    "baseRef": "main",
                    "objective": "DAG test",
                    "leadAgent": "Claude Code"
                }),
            },
        );
        assert!(!mismatch.ok);
        assert_eq!(
            mismatch.error.unwrap().code,
            ErrorCode::IdempotencyParamMismatch
        );

        // Self-asserted authority rejected.
        let forged = svc.execute(
            &human,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: "req-forged".into(),
                command: "run.create".into(),
                params: json!({
                    "projectId": "billing-api",
                    "baseRef": "main",
                    "objective": "Forged",
                    "leadAgent": "Claude Code",
                    "role": "human"
                }),
            },
        );
        assert!(!forged.ok);
        assert_eq!(forged.error.unwrap().code, ErrorCode::Unauthorized);

        // Create Task A and dependent Task B; verify B unlocks once when A settles.
        let (task_a, task_b) = svc
            .with_store(|s| {
                let (a, st_a, _) = s
                    .create_task(
                        &CreateTaskParams {
                            run_id: run_id.clone(),
                            title: "A".into(),
                            agent_id: "Claude Code".into(),
                            parent_task_id: None,
                            depends_on: vec![],
                            spec: json!({}),
                            requested_scope: vec![],
                            branch: None,
                        },
                        2_000,
                    )
                    .map_err(|e| e.message_key)?;
                assert_eq!(st_a, "ready");
                let (b, st_b, _) = s
                    .create_task(
                        &CreateTaskParams {
                            run_id: run_id.clone(),
                            title: "B".into(),
                            agent_id: "Codex".into(),
                            parent_task_id: None,
                            depends_on: vec![a.clone()],
                            spec: json!({}),
                            requested_scope: vec![],
                            branch: None,
                        },
                        2_001,
                    )
                    .map_err(|e| e.message_key)?;
                assert_eq!(st_b, "pending");
                // Cycle detection: A depending on B must fail with DAG_CYCLE.
                let cyc = s.add_dependency(&a, &b).unwrap_err();
                assert_eq!(cyc.code, ErrorCode::DagCycle);
                Ok((a, b))
            })
            .unwrap();
        let disp = svc
            .with_store(|s| Ok(s.claim_next(2_010).unwrap().unwrap()))
            .unwrap();
        assert_eq!(disp.task_id, task_a);
        svc.with_store(|s| {
            s.mark_dispatch_active(&disp.dispatch_id, 2_015).unwrap();
            s.worker_done(
                &WorkerDoneParams {
                    task_id: task_a.clone(),
                    dispatch_id: disp.dispatch_id.clone(),
                    revision: "2".into(),
                    outcome: WorkerOutcome::Succeeded,
                    evidence_refs: vec![],
                },
                2_020,
            )
            .unwrap();
            let (promoted, _) = s.confirm_stop(&disp.dispatch_id, 2_030).unwrap();
            assert_eq!(promoted, vec![task_b.clone()]);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn spike_invariants_circuit_breaker_and_sent_unobserved_guard() {
        let mut store = OrchestrationStore::open_in_memory("gen-3").unwrap();
        let run_id = make_run(&mut store);
        let _task = make_task(&mut store, &run_id, "Flaky Start", vec![]);

        // sent_unobserved cannot be counted as a start failure (O1).
        let d1 = store.claim_next(100).unwrap().unwrap();
        store
            .record_submission(&d1.dispatch_id, SubmissionState::SentUnobserved, 105)
            .unwrap();
        let err = store
            .record_start_failure(&d1.dispatch_id, "timeout", 110)
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Conflict);

        // Confirmed not sent -> 3 failures trip circuit_broken.
        store
            .record_submission(&d1.dispatch_id, SubmissionState::ConfirmedNotSent, 115)
            .unwrap();
        assert_eq!(
            store
                .record_start_failure(&d1.dispatch_id, "fail-1", 120)
                .unwrap(),
            "ready"
        );
        let d2 = store.claim_next(130).unwrap().unwrap();
        assert_eq!(
            store
                .record_start_failure(&d2.dispatch_id, "fail-2", 140)
                .unwrap(),
            "ready"
        );
        let d3 = store.claim_next(150).unwrap().unwrap();
        assert_eq!(
            store
                .record_start_failure(&d3.dispatch_id, "fail-3", 160)
                .unwrap(),
            "circuit_broken"
        );
        assert!(store.claim_next(170).unwrap().is_none());
    }

    #[test]
    fn spike_invariants_mailbox_generation_fence_and_writer_lease() {
        let mut store = OrchestrationStore::open_in_memory("gen-4").unwrap();
        let run_id = make_run(&mut store);
        let (_, deliveries, _) = store
            .send_mail(
                "coordinator",
                &SendMailParams {
                    run_id: run_id.clone(),
                    mailbox_id: "mb-1".into(),
                    recipients: vec!["mb-1".into()],
                    message_type: "directive".into(),
                    body: "Check constraints".into(),
                    reply_to: None,
                },
                1_000,
            )
            .unwrap();
        let d_id = deliveries[0].clone();
        let first = store.check_mail("mb-1", 5_000, 1_100).unwrap();
        assert_eq!(first.len(), 1);
        assert!(!first[0].redelivered);

        // Consumer takeover bumps generation -> stale generation ack must fail (O4).
        let new_gen = store.bump_mailbox_generation("mb-1").unwrap();
        assert_eq!(new_gen, 2);
        let stale = store
            .ack_mail(
                &AckMailParams {
                    mailbox_id: "mb-1".into(),
                    delivery_id: d_id.clone(),
                    consumer_generation: 1,
                },
                1_200,
            )
            .unwrap_err();
        assert_eq!(stale.code, ErrorCode::StaleRevision);

        // After lease expires, new consumer gets redelivered=true and ack succeeds idempotently.
        let second = store.check_mail("mb-1", 5_000, 7_000).unwrap();
        assert_eq!(second.len(), 1);
        assert!(second[0].redelivered);
        assert!(
            store
                .ack_mail(
                    &AckMailParams {
                        mailbox_id: "mb-1".into(),
                        delivery_id: d_id.clone(),
                        consumer_generation: 2,
                    },
                    7_100,
                )
                .unwrap()
        );
        // Duplicate ack is idempotent (returns false, no error).
        assert!(
            !store
                .ack_mail(
                    &AckMailParams {
                        mailbox_id: "mb-1".into(),
                        delivery_id: d_id,
                        consumer_generation: 2,
                    },
                    7_200,
                )
                .unwrap()
        );

        // Second writer lease on same profile dir must be rejected (§2.2 / AC-01).
        let dir = tempfile::tempdir().unwrap();
        let _first_writer = WriterLease::try_acquire(dir.path()).unwrap();
        #[cfg(unix)]
        {
            let second_writer = WriterLease::try_acquire(dir.path()).err().unwrap();
            assert_eq!(second_writer.code, ErrorCode::RuntimeUnavailable);
        }
    }

    #[test]
    fn spike_protocol_vectors_legacy_migration_and_backup_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("orch.db");
        let mut store = OrchestrationStore::open(&db_path, "gen-5").unwrap();
        let records = vec![
            LegacyThreadRecord {
                source_kind: "chat_thread".into(),
                source_id: "th-1".into(),
                source_revision: "v1".into(),
                title: "Existing thread".into(),
                created_at_ms: 1_000,
                payload: json!({ "messages": 3 }),
            },
            LegacyThreadRecord {
                source_kind: "".into(),
                source_id: "corrupt-1".into(),
                source_revision: "v1".into(),
                title: "".into(),
                created_at_ms: 1_001,
                payload: json!({}),
            },
        ];
        let r1 = store.migrate_legacy_threads(&records, 2_000).unwrap();
        assert_eq!(r1.imported, 1);
        assert_eq!(r1.quarantined, 1);
        // Re-running migration does not duplicate imported or quarantined threads (AC-17).
        let r2 = store.migrate_legacy_threads(&records, 2_100).unwrap();
        assert_eq!(r2.imported, 0);
        assert_eq!(r2.quarantined, 0);
        assert_eq!(r2.skipped_duplicates, 2);

        let backup_path = dir.path().join("backup/orch.bak.db");
        store.backup_to_path(&backup_path).unwrap();
        assert!(backup_path.exists());
    }

    fn review_ticket(
        store: &mut OrchestrationStore,
    ) -> crate::orchestration::approval::ApprovalDecisionInput {
        use crate::orchestration::approval::{ApprovalDecisionInput, OperationPlan};

        let run_id = make_run(store);
        let task_id = make_task(store, &run_id, "Review file edit", vec![]);
        let dispatch = store.claim_next(1_100).unwrap().unwrap();
        store
            .mark_dispatch_active(&dispatch.dispatch_id, 1_200)
            .unwrap();
        let plan = OperationPlan {
            run_id,
            task_id,
            dispatch_id: dispatch.dispatch_id,
            target_id: "src/feature.rs".into(),
            command: "worktree.write".into(),
            canonical_args: json!({"path": "src/feature.rs"}),
            person_only: true,
            owner_label: "main".into(),
            preview: json!({"diff": "+1 -1"}),
            expires_at_ms: Some(5_000),
        };
        let (approval_id, preview_hash, _) = store.create_approval(&plan, 1_300).unwrap();
        ApprovalDecisionInput {
            approval_id,
            expected_revision: 1,
            expected_owner_label: "main".into(),
            preview_hash,
            decision: "allow".into(),
            reason: None,
        }
    }

    #[test]
    fn review_read_only_window_cannot_decide_from_shared_snapshot() {
        let mut store = OrchestrationStore::open_in_memory("profile").unwrap();
        let input = review_ticket(&mut store);
        let observer = AuthenticatedPrincipal::desktop_human("detached", 1_400);
        let owner = AuthenticatedPrincipal::desktop_human("main", 1_400);
        let snapshot = store.build_snapshot("observer".into()).unwrap();
        assert_eq!(
            snapshot.approvals[0]["ownerLabel"],
            input.expected_owner_label
        );
        let result = store.decide_approval(&observer, &input, 1_500);
        assert!(result.is_err(), "A read-only observer committed {result:?}");
        assert_eq!(
            store.decide_approval(&owner, &input, 1_600).unwrap().0,
            "allowed"
        );
    }

    #[test]
    fn review_approval_expiring_between_decision_and_execution_is_not_consumable() {
        let mut store = OrchestrationStore::open_in_memory("profile").unwrap();
        let input = review_ticket(&mut store);
        let owner = AuthenticatedPrincipal::desktop_human("main", 1_400);
        store.decide_approval(&owner, &input, 4_999).unwrap();
        assert!(store.consume_approval(&input.approval_id, 5_001).is_err());
    }

    fn review_gated_task() -> (OrchestrationStore, String) {
        let mut store = OrchestrationStore::open_in_memory("profile").unwrap();
        let run = make_run(&mut store);
        let task = make_task(&mut store, &run, "Gated edit", vec![]);
        let (gate, _) = store.create_gate(&run, &task, Some(2_000), 1_100).unwrap();
        assert!(store.claim_next(1_200).unwrap().is_none());
        (store, gate)
    }

    #[test]
    fn review_explicit_gate_approval_admits_one_dispatch() {
        let (mut store, gate) = review_gated_task();
        store
            .resolve_gate(&gate, 1, "allow", "human", None, 1_500)
            .unwrap();
        assert!(store.claim_next(1_501).unwrap().is_some());
        assert!(store.claim_next(1_502).unwrap().is_none());
    }

    #[test]
    fn review_denied_gate_keeps_the_task_out_of_the_ready_queue() {
        let (mut store, gate) = review_gated_task();
        store
            .resolve_gate(&gate, 1, "deny", "human", None, 1_500)
            .unwrap();
        assert!(store.claim_next(1_501).unwrap().is_none());
    }

    #[test]
    fn review_late_gate_click_does_not_unblock_dispatch() {
        let (mut store, gate) = review_gated_task();
        let error = store
            .resolve_gate(&gate, 1, "allow", "human", None, 2_001)
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::Expired);
        assert!(store.claim_next(2_002).unwrap().is_none());
    }

    #[test]
    fn review_slot_limit_survives_database_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("orchestration.db");
        {
            let mut store = OrchestrationStore::open(&path, "profile").unwrap();
            assert_eq!(store.set_max_concurrent_slots(2), 2);
        }
        let reopened = OrchestrationStore::open(&path, "profile").unwrap();
        let snap = reopened.build_snapshot("reopened".into()).unwrap();
        assert_eq!(snap.settings["maxConcurrentSlots"], 2);
    }

    #[test]
    fn reopen_fences_lost_worker_without_replaying_or_forgiving_its_slot() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("orch.db");
        let mut store = OrchestrationStore::open(&db, "first").unwrap();
        let ticket = review_ticket(&mut store);
        store
            .decide_approval(
                &AuthenticatedPrincipal::desktop_human("main", 1400),
                &ticket,
                1500,
            )
            .unwrap();
        drop(store);
        let mut store = OrchestrationStore::open(&db, "second").unwrap();
        let snapshot = store.build_snapshot("after".into()).unwrap();
        assert_eq!(snapshot.tasks[0]["dispatchState"], "fenced");
        assert_eq!(snapshot.tasks[0]["failureReason"], "EXIT_UNVERIFIED");
        assert_eq!(snapshot.approvals[0]["state"], "expired");
        assert!(store.consume_approval(&ticket.approval_id, 1600).is_err());
        assert!(
            store
                .retry_task(snapshot.tasks[0]["id"].as_str().unwrap(), 1700)
                .is_err()
        );
        assert_eq!(store.active_slot_count().unwrap(), 1);
        let seq = store.watermark_seq().unwrap();
        drop(store);
        let reopened = OrchestrationStore::open(&db, "third").unwrap();
        assert_eq!(reopened.watermark_seq().unwrap(), seq);
        assert!(reopened.events_since("third", 0, 100).unwrap().is_empty());
    }

    #[test]
    fn approval_cannot_cross_a_resume_epoch_and_late_answers_do_not_queue() {
        let mut store = OrchestrationStore::open_in_memory("qa").unwrap();
        let ticket = review_ticket(&mut store);
        let snapshot = store.build_snapshot("main".into()).unwrap();
        let dispatch = snapshot.tasks[0]["activeDispatchId"]
            .as_str()
            .unwrap()
            .to_owned();
        let (qid, _) = store
            .ask_question(
                &AskQuestionParams {
                    dispatch_id: dispatch.clone(),
                    question_id: None,
                    body: "Which branch?".into(),
                    allowed_responders: vec!["human".into()],
                    deadline_ms: Some(2000),
                },
                1400,
            )
            .unwrap();
        let answer = AnswerQuestionParams {
            question_id: qid,
            dispatch_id: dispatch.clone(),
            revision: "1".into(),
            body: "main".into(),
        };
        assert!(store.answer_question("human", &answer, 2000).is_err());
        let mut blank = answer.clone();
        blank.body = "  ".into();
        assert!(store.answer_question("human", &blank, 1500).is_err());
        store.answer_question("human", &answer, 1600).unwrap();
        store.on_provider_idle(&dispatch, 1700).unwrap();
        let claimed = store.claim_next(1800).unwrap().unwrap();
        assert!(claimed.resumed);
        assert!(
            store
                .decide_approval(
                    &AuthenticatedPrincipal::desktop_human("main", 1800),
                    &ticket,
                    1900
                )
                .is_err()
        );
    }

    #[test]
    fn atomic_plan_events_match_replay_and_a_stale_batch_rolls_back() {
        let service = OrchestrationService::open_in_memory("p").unwrap();
        let human = AuthenticatedPrincipal::desktop_human("main", 0);
        let mut feed = service.event_receiver();
        let send = |command: &str, id: &str, params| {
            service.execute(
                &human,
                OrchestrationRequest {
                    protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                    command: command.into(),
                    request_id: id.into(),
                    params,
                },
            )
        };
        let params =
            json!({"projectId":"p","baseRef":"main","objective":"Check","leadAgent":"Codex"});
        let created = send("run.plan", "create", params.clone());
        assert!(created.ok);
        let replay = send(
            "events.since",
            "read",
            json!({"generation":"p","afterSeq":"0"}),
        );
        let replay = replay.result.unwrap();
        let events = replay["events"].as_array().unwrap();
        assert!(events.len() >= 4);
        for event in events {
            assert_eq!(&json!(feed.try_recv().unwrap()), event);
        }
        assert_eq!(send("run.plan", "create", params).result, created.result);
        assert!(feed.try_recv().is_err());
        let snap = service.subscribe("main").unwrap();
        let task = &snap.tasks[0];
        assert_eq!(snap.tasks[1]["dependsOn"], json!([task["id"]]));
        let mut p = json!({"taskId":task["id"],"snapshotId":task["review"]["id"]});
        let mut note = p.clone();
        note["id"] = json!("note");
        note["body"] = json!("Check the base");
        note["startLine"] = json!(1);
        note["endLine"] = json!(1);
        assert!(send("review.annotate", "draft", note).ok);
        p["ids"] = json!(["note", "missing"]);
        assert!(!send("review.send", "batch", p.clone()).ok);
        assert_eq!(
            service.subscribe("main").unwrap().annotations[0]["status"],
            "draft"
        );
        p["id"] = json!("note");
        assert!(send("review.discard", "undo", p).ok);
        assert_eq!(service.subscribe("main").unwrap().annotations, json!([]));
    }

    #[test]
    fn delegated_scope_cannot_exceed_any_ancestor() {
        let mut store = OrchestrationStore::open_in_memory("p").unwrap();
        let run_id = make_run(&mut store);
        let parent = make_task(&mut store, &run_id, "Inspect", vec![]);
        let mut child = CreateTaskParams {
            run_id,
            title: "delegate".into(),
            agent_id: "Codex".into(),
            parent_task_id: Some(parent),
            depends_on: vec![],
            branch: None,
            spec: json!({}),
            requested_scope: vec!["worktree:write".into()],
        };
        assert_eq!(
            store.create_task(&child, 1020).unwrap_err().code,
            ErrorCode::ScopeDenied
        );
        child.requested_scope.clear();
        let (id, _, _) = store.create_task(&child, 1030).unwrap();
        child.parent_task_id = Some(id);
        child.requested_scope.push("worktree:read".into());
        assert_eq!(
            store.create_task(&child, 1040).unwrap_err().code,
            ErrorCode::ScopeDenied
        );
        assert_eq!(
            store
                .list_tasks_json(None)
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn review_failed_validation_does_not_leave_a_request_in_flight() {
        let service = OrchestrationService::open_in_memory("profile").unwrap();
        let principal = AuthenticatedPrincipal::desktop_human("main", 1_000);
        let request = OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            command: "run.create".into(),
            request_id: "invalid-run".into(),
            params: json!({}),
        };
        let first = service.execute(&principal, request.clone()).error.unwrap();
        assert_eq!(first.code, ErrorCode::InvalidInput);
        let repeated = service.execute(&principal, request).error.unwrap();
        assert_eq!(repeated.code, first.code);
        assert_eq!(service.subscribe("main").unwrap().runs, json!([]));
    }
}
