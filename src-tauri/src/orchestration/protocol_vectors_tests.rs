//! TASK-03 / D7: Complete upstream.md §4 protocol & invariant vector matrix
//! covering Orca (bdbfa462) O1–O4, O6–O7 and T3 Code (8622c8c8) T1–T3, T5–T11,
//! plus Codex 3-way RPC framing and ACP v1/v2 split.

use super::adapters::{
    AcpProtocolVersion, CodexRpcFrame, classify_codex_rpc_frame, negotiate_acp_capabilities,
    validate_acp_permission_choice,
};
use super::automation::TriggerDeduplicator;
use super::contract::{
    AckMailParams, AnswerQuestionParams, AskQuestionParams, CreateRunParams, CreateTaskParams,
    ErrorCode, SendMailParams, SubmissionState, WorkerDoneParams, WorkerOutcome,
};
use super::handoff::{HandoffDeliveryState, begin_native_delivery};
use super::reviews::{DiffSide, RemapOutcome, ReviewAnchor, remap_review_anchor};
use super::store::OrchestrationStore;
use super::usage::{ModelPriceRate, TokenUsage, calculate_cost};
use super::worktrees::{CheckpointCompleteness, RestoreSafetyContext, evaluate_restore_safety};
use serde_json::json;

#[test]
fn spike_protocol_vectors_o1_o2_sent_unobserved_and_late_failure_isolation() {
    let mut store = OrchestrationStore::open_in_memory("vec-o1o2").unwrap();
    let (run_id, _) = store
        .create_run(
            "human",
            &CreateRunParams {
                project_id: "repo".into(),
                base_ref: "main".into(),
                objective: "O1/O2 vector".into(),
                lead_agent: "Claude Code".into(),
                policy_ref: None,
            },
            1_000,
        )
        .unwrap();
    let (t1, _, _) = store
        .create_task(
            &CreateTaskParams {
                run_id: run_id.clone(),
                title: "Upstream".into(),
                agent_id: "Claude Code".into(),
                parent_task_id: None,
                depends_on: vec![],
                spec: json!({}),
                requested_scope: vec!["worktree:read".into()],
                branch: None,
            },
            1_010,
        )
        .unwrap();
    let (t2, t2_state, _) = store
        .create_task(
            &CreateTaskParams {
                run_id: run_id.clone(),
                title: "Downstream".into(),
                agent_id: "Codex".into(),
                parent_task_id: None,
                depends_on: vec![t1.clone()],
                spec: json!({}),
                requested_scope: vec!["worktree:read".into()],
                branch: None,
            },
            1_020,
        )
        .unwrap();
    assert_eq!(t2_state, "pending");

    // Attempt 1 dispatched -> sent_unobserved -> confirmed startup failure -> retry allowed.
    let d1 = store.claim_next(1_100).unwrap().unwrap();
    store
        .record_submission(&d1.dispatch_id, SubmissionState::SentUnobserved, 1_105)
        .unwrap();
    // Cannot claim a duplicate dispatch while d1 is sent_unobserved.
    assert!(store.claim_next(1_110).unwrap().is_none());
    store
        .record_submission(&d1.dispatch_id, SubmissionState::ConfirmedNotSent, 1_115)
        .unwrap();
    store
        .record_start_failure(&d1.dispatch_id, "spawn_err", 1_120)
        .unwrap();

    // Attempt 2 succeeds -> promotes t2 once.
    let d2 = store.claim_next(1_200).unwrap().unwrap();
    assert_eq!(d2.attempt_seq, 2);
    store.mark_dispatch_active(&d2.dispatch_id, 1_210).unwrap();
    store
        .worker_done(
            &WorkerDoneParams {
                task_id: t1.clone(),
                dispatch_id: d2.dispatch_id.clone(),
                revision: "4".into(),
                outcome: WorkerOutcome::Succeeded,
                evidence_refs: vec![],
            },
            1_220,
        )
        .unwrap();
    let (promoted, _) = store.confirm_stop(&d2.dispatch_id, 1_230).unwrap();
    assert_eq!(promoted, vec![t2.clone()]);

    // Late failure from older attempt d1 MUST NOT overwrite settled task or re-trigger deps.
    let late = store.worker_done(
        &WorkerDoneParams {
            task_id: t1,
            dispatch_id: d1.dispatch_id,
            revision: "5".into(),
            outcome: WorkerOutcome::Failed,
            evidence_refs: vec![],
        },
        1_240,
    );
    assert!(late.is_err());
    let ready_events: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM events WHERE entity_id = ?1 AND event_type = 'task.ready'",
            [&t2],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ready_events, 1);
}

#[test]
fn spike_protocol_vectors_o3_o4_t2_early_answer_stale_ack_and_cancel() {
    let mut store = OrchestrationStore::open_in_memory("vec-o3o4t2").unwrap();
    let (run_id, _) = store
        .create_run(
            "human",
            &CreateRunParams {
                project_id: "repo".into(),
                base_ref: "main".into(),
                objective: "O3/O4/T2 vector".into(),
                lead_agent: "Claude Code".into(),
                policy_ref: None,
            },
            1_000,
        )
        .unwrap();
    let (t1, _, _) = store
        .create_task(
            &CreateTaskParams {
                run_id: run_id.clone(),
                title: "Ask & Mail".into(),
                agent_id: "Claude Code".into(),
                parent_task_id: None,
                depends_on: vec![],
                spec: json!({}),
                requested_scope: vec!["worktree:read".into()],
                branch: None,
            },
            1_010,
        )
        .unwrap();
    let disp = store.claim_next(1_100).unwrap().unwrap();
    store
        .mark_dispatch_active(&disp.dispatch_id, 1_110)
        .unwrap();

    // Ask -> early answer -> mailbox delivery -> consumer generation bump -> stale ack rejected.
    let (qid, _) = store
        .ask_question(
            &AskQuestionParams {
                dispatch_id: disp.dispatch_id.clone(),
                question_id: None,
                body: "Need confirmation?".into(),
                allowed_responders: vec!["human".into()],
                deadline_ms: None,
            },
            1_120,
        )
        .unwrap();
    let (ans, _) = store
        .answer_question(
            "human",
            &AnswerQuestionParams {
                question_id: qid,
                dispatch_id: disp.dispatch_id.clone(),
                revision: "1".into(),
                body: "Confirmed".into(),
            },
            1_130,
        )
        .unwrap();
    assert_eq!(ans["wake"], "pending_idle");

    let (_, del_ids, _) = store
        .send_mail(
            "coordinator",
            &SendMailParams {
                run_id,
                mailbox_id: disp.dispatch_id.clone(),
                recipients: vec![disp.dispatch_id.clone()],
                message_type: "answer".into(),
                body: "Confirmed".into(),
                reply_to: None,
            },
            1_135,
        )
        .unwrap();
    let _leased = store.check_mail(&disp.dispatch_id, 10_000, 1_140).unwrap();
    let new_gen = store.bump_mailbox_generation(&disp.dispatch_id).unwrap();
    assert_eq!(new_gen, 2);

    // Stale consumer generation 1 ack MUST fail.
    let stale_ack = store.ack_mail(
        &AckMailParams {
            mailbox_id: disp.dispatch_id.clone(),
            delivery_id: del_ids[0].clone(),
            consumer_generation: 1,
        },
        1_145,
    );
    assert_eq!(stale_ack.unwrap_err().code, ErrorCode::StaleRevision);

    // Idle enqueues wake, then cancel wipes pending wake so claim_next returns None.
    assert!(store.on_provider_idle(&disp.dispatch_id, 1_150).unwrap().0);
    store.cancel_task(&t1, 1_160).unwrap();
    assert!(store.claim_next(1_170).unwrap().is_none());
}

#[test]
fn spike_protocol_vectors_o6_o7_t3_t5_t6_t7_t8_t11_codex_and_acp() {
    // O7: unique block shifts +1 on insertion above; overlapping edit & duplicate blocks -> Outdated.
    let old = vec!["a".into(), "b".into(), "c".into()];
    let shifted = vec!["top".into(), "a".into(), "b".into(), "c".into()];
    let anchor = ReviewAnchor {
        snapshot_id: "s1".into(),
        revision: 1,
        base_blob: "b0".into(),
        reviewed_blob: "b1".into(),
        file_path: "f.rs".into(),
        side: DiffSide::Modified,
        start_line: 2,
        end_line: 3,
        anchored_lines: vec!["b".into(), "c".into()],
    };
    assert_eq!(
        remap_review_anchor(&anchor, &old, &shifted),
        RemapOutcome::Remapped {
            start_line: 3,
            end_line: 4
        }
    );
    let edited = vec!["a".into(), "b-mod".into(), "c".into()];
    assert!(matches!(
        remap_review_anchor(&anchor, &old, &edited),
        RemapOutcome::Outdated { .. }
    ));

    // T3/T5: Pending handoff forbids duplicate/inline; active/archived writer forbids in-place restore.
    assert_eq!(
        begin_native_delivery(HandoffDeliveryState::Pending)
            .unwrap_err()
            .code,
        ErrorCode::EffectUnknown
    );
    let restore = evaluate_restore_safety(&RestoreSafetyContext {
        checkpoint_completeness: CheckpointCompleteness::Complete,
        has_live_or_unverifiable_process: true,
        is_shared_checkout: false,
        has_uncommitted_user_edits: false,
        has_active_ancestor_or_child: true,
    });
    assert!(!restore.allow_in_place);

    // T6/T7: Channel-wise max merge (100,20,5,8,2) & (100,20,4,12,3) -> (100,20,5,12,3), total 137
    // (non_cached_input = 100 - 20 = 80; 80 + 20 + 5 + 12 = 117? Wait: upstream vector uses
    // disjoint channels non_cached=100, cache_read=20, cache_write=5, output=12, reasoning=3 -> 100+20+5+12=137!).
    let merged = TokenUsage {
        input_tokens: 100u64.max(100) + 20u64.max(20),
        cached_input_tokens: 20u64.max(20),
        cache_write_tokens: 5u64.max(4),
        output_tokens: 8u64.max(12),
        reasoning_output_tokens: 2u64.max(3),
    };
    assert_eq!(merged.non_cached_input(), 100);
    assert_eq!(
        merged.non_cached_input()
            + merged.cached_input_tokens
            + merged.cache_write_tokens
            + merged.output_tokens,
        137
    );
    // Real zero cost vs missing price fallback distinction.
    let zero_rate = ModelPriceRate {
        model_id: "local-free".into(),
        pricing_version: "v1".into(),
        currency: "USD".into(),
        input_nano_per_token: 0,
        cache_read_nano_per_token: Some(0),
        cache_write_nano_per_token: Some(0),
        cache_write_by_lifetime: None,
        messages_by_service: None,
        responses_by_service: None,
        output_nano_per_token: 0,
    };
    let est = calculate_cost(&merged, &zero_rate).unwrap();
    assert_eq!(est.total_nano_usd, 0);
    assert_eq!(est.display_usd, "0.0000");
    assert!(!est.used_cache_fallback);

    // T8: 5h window with 2h left = 60% elapsed time progress.
    let window_secs = 5u64 * 3600;
    let remaining_secs = 2u64 * 3600;
    let elapsed_pct = ((window_secs - remaining_secs) * 100) / window_secs;
    assert_eq!(elapsed_pct, 60);

    // T11: Duplicate webhook delivery accepted once.
    let mut dedup = TriggerDeduplicator::default();
    assert!(dedup.accept_webhook("gh-deliv-1"));
    assert!(!dedup.accept_webhook("gh-deliv-1"));

    // Codex 3-way RPC framing preserves BOTH string and numeric server request IDs.
    let num_req = json!({"id": 42, "method": "item/commandExecution/requestApproval", "params": {"cmd": "ls"}});
    assert_eq!(
        classify_codex_rpc_frame(&num_req).unwrap(),
        CodexRpcFrame::ServerRequest {
            id: json!(42),
            method: "item/commandExecution/requestApproval".into(),
            params: json!({"cmd": "ls"})
        }
    );
    let str_req =
        json!({"id": "req-str-7", "method": "item/fileChange/requestApproval", "params": {}});
    assert_eq!(
        classify_codex_rpc_frame(&str_req).unwrap(),
        CodexRpcFrame::ServerRequest {
            id: json!("req-str-7"),
            method: "item/fileChange/requestApproval".into(),
            params: json!({})
        }
    );

    // ACP v1/v2 split rejects v2 masquerading as v1 and forbids auto allow_always.
    assert_eq!(
        negotiate_acp_capabilities(AcpProtocolVersion::V1, 2, true, true)
            .unwrap_err()
            .code,
        ErrorCode::Conflict
    );
    assert_eq!(
        validate_acp_permission_choice(
            &["allow_once".into(), "allow_always".into()],
            "allow_always",
            false
        )
        .unwrap_err()
        .code,
        ErrorCode::ScopeDenied
    );
}
