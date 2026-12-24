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
        // Re-running migration does not duplicate imported threads (AC-17).
        let r2 = store.migrate_legacy_threads(&records, 2_100).unwrap();
        assert_eq!(r2.imported, 0);
        assert_eq!(r2.skipped_duplicates, 1);

        let backup_path = dir.path().join("backup/orch.bak.db");
        store.backup_to_path(&backup_path).unwrap();
        assert!(backup_path.exists());
    }
}
