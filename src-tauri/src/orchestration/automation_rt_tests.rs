//! Tests for persistent Cron/DST, HMAC-SHA256 webhook ingress, and PR babysit reactor (TASK-21b).

use super::*;
use crate::orchestration::contract::CreateTaskParams;

fn sign(secret: &[u8], body: &[u8]) -> String {
    let mut mac = HmacSha256::new_from_slice(secret).unwrap();
    mac.update(body);
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

#[test]
fn cron_dst_dedupe_webhook_raw_hmac_persistence_and_blocked_reasons() {
    let mut store = OrchestrationStore::open_in_memory("gen-auto").unwrap();
    store
        .register_automation_trigger(
            &TriggerRegistration {
                id: "trig-nightly".into(),
                kind: "cron".into(),
                owner: "human".into(),
                project_id: "billing".into(),
                timezone: "America/New_York".into(),
                schedule: "30 1 * * *".into(),
                template_objective: "Nightly audit".into(),
                lead_agent: "Claude Code".into(),
                base_ref: "main".into(),
                required_credential_key: None,
            },
            1_000,
        )
        .unwrap();

    let slot = canonicalize_dst_cron_slot_utc_sec("America/New_York", 2025, 11, 2, 1, 30).unwrap();
    assert_eq!(
        store
            .fire_cron_trigger("trig-nightly", slot, false, false, true, 2_000)
            .unwrap(),
        TriggerFireOutcome::BlockedCredentials
    );
    assert_eq!(
        store
            .fire_cron_trigger("trig-nightly", slot, false, true, false, 2_010)
            .unwrap(),
        TriggerFireOutcome::BlockedBudget
    );
    assert!(matches!(
        store
            .fire_cron_trigger("trig-nightly", slot, false, true, true, 2_020)
            .unwrap(),
        TriggerFireOutcome::CreatedRun { .. }
    ));
    assert_eq!(
        store
            .fire_cron_trigger("trig-nightly", slot, false, true, true, 2_030)
            .unwrap(),
        TriggerFireOutcome::SkippedDuplicate
    );

    store
        .register_automation_trigger(
            &TriggerRegistration {
                id: "trig-web".into(),
                kind: "webhook".into(),
                owner: "human".into(),
                project_id: "webhook-disposable".into(),
                timezone: "UTC".into(),
                schedule: "webhook".into(),
                template_objective: "Pinned template".into(),
                lead_agent: "Claude Code".into(),
                base_ref: "release/v2".into(),
                required_credential_key: None,
            },
            2_031,
        )
        .unwrap();
    let secret = b"whsec_test_123456";
    let raw_body =
        br#"{"triggerId":"trig-web", "deliveryId":"deliv-1","sentAtSec":3000,"ref":"release/v2"}"#;
    let sig = sign(secret, raw_body);
    let reserialized =
        br#"{"triggerId":"trig-web","deliveryId":"deliv-1","sentAtSec":3000,"ref":"release/v2"}"#;
    assert_eq!(
        verify_webhook_hmac_sha256(secret, reserialized, &sig)
            .unwrap_err()
            .code,
        ErrorCode::Unauthorized
    );
    assert_eq!(
        store
            .ingest_webhook_delivery(
                "trig-web", "deliv-1", secret, raw_body, &sig, 3000, true, false, 3_000_000
            )
            .unwrap(),
        TriggerFireOutcome::BlockedBudget
    );
    // Changed unsigned headers cannot refresh/relabel the authenticated event.
    assert_eq!(
        store
            .ingest_webhook_delivery(
                "trig-web", "new-id", secret, raw_body, &sig, 3000, true, true, 3_000_010
            )
            .unwrap_err()
            .code,
        ErrorCode::Unauthorized
    );
    assert_eq!(
        store
            .ingest_webhook_delivery(
                "trig-web", "deliv-1", secret, raw_body, &sig, 3001, true, true, 3_001_000
            )
            .unwrap_err()
            .code,
        ErrorCode::Unauthorized
    );
    assert!(matches!(
        store
            .ingest_webhook_delivery(
                "trig-web", "deliv-1", secret, raw_body, &sig, 3000, true, true, 3_001_000
            )
            .unwrap(),
        TriggerFireOutcome::CreatedRun { .. }
    ));
    assert_eq!(
        store
            .ingest_webhook_delivery(
                "trig-web", "deliv-1", secret, raw_body, &sig, 3000, true, true, 3_002_000
            )
            .unwrap(),
        TriggerFireOutcome::SkippedDuplicate
    );
    let bad_body =
        br#"{"triggerId":"trig-web","deliveryId":"deliv-2","sentAtSec":3000,"role":"human"}"#;
    let bad_sig = sign(secret, bad_body);
    assert_eq!(
        store
            .ingest_webhook_delivery(
                "trig-web", "deliv-2", secret, bad_body, &bad_sig, 3000, true, true, 3_002_000
            )
            .unwrap_err()
            .code,
        ErrorCode::Unauthorized
    );
    let wrong_branch =
        br#"{"triggerId":"trig-web","deliveryId":"deliv-3","sentAtSec":3000,"ref":"other"}"#;
    assert_eq!(
        store
            .ingest_webhook_delivery(
                "trig-web",
                "deliv-3",
                secret,
                wrong_branch,
                &sign(secret, wrong_branch),
                3000,
                true,
                true,
                3_002_000
            )
            .unwrap_err()
            .code,
        ErrorCode::Unauthorized
    );
}

#[test]
fn cron_overlap_consumes_slot_and_missed_block_never_fires_late() {
    let mut store = OrchestrationStore::open_in_memory("gen-cron-skip").unwrap();
    store
        .register_automation_trigger(
            &TriggerRegistration {
                id: "cron-skip".into(),
                kind: "cron".into(),
                owner: "human".into(),
                project_id: "repo".into(),
                timezone: "UTC".into(),
                schedule: "* * * * *".into(),
                template_objective: "test".into(),
                lead_agent: "Taomni Built-in".into(),
                base_ref: "main".into(),
                required_credential_key: None,
            },
            0,
        )
        .unwrap();
    assert_eq!(
        store
            .fire_cron_trigger("cron-skip", 60, true, true, true, 60_000)
            .unwrap(),
        TriggerFireOutcome::SkippedOverlap
    );
    assert_eq!(
        store
            .fire_cron_trigger("cron-skip", 60, false, true, true, 61_000)
            .unwrap(),
        TriggerFireOutcome::SkippedDuplicate
    );
    assert_eq!(
        store
            .fire_cron_trigger("cron-skip", 120, false, false, true, 120_000)
            .unwrap(),
        TriggerFireOutcome::BlockedCredentials
    );
    let watermark = store.watermark_seq().unwrap();
    assert_eq!(
        store
            .fire_cron_trigger("cron-skip", 120, false, false, true, 121_000)
            .unwrap(),
        TriggerFireOutcome::BlockedCredentials
    );
    assert_eq!(store.watermark_seq().unwrap(), watermark);
    store
        .expire_blocked_cron_slot("cron-skip", None, 180_000)
        .unwrap();
    assert_eq!(
        store
            .fire_cron_trigger("cron-skip", 120, false, true, true, 181_000)
            .unwrap(),
        TriggerFireOutcome::SkippedDuplicate
    );
    assert_eq!(
        store
            .conn
            .query_row("SELECT count(*) FROM runs", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn pr_babysit_30s_2m_comment_only_10_progress_reset_8_read_failures_and_merge_termination() {
    let mut store = OrchestrationStore::open_in_memory("gen-prw").unwrap();
    let (run_id, _) = store
        .create_run(
            "human",
            &CreateRunParams {
                project_id: "billing".into(),
                base_ref: "main".into(),
                objective: "PR watch".into(),
                lead_agent: "Claude Code".into(),
                policy_ref: None,
            },
            1_000,
        )
        .unwrap();
    let (root_task, _, _) = store
        .create_task(
            &CreateTaskParams {
                run_id: run_id.clone(),
                title: "Root PR".into(),
                agent_id: "Claude Code".into(),
                parent_task_id: None,
                depends_on: vec![],
                spec: json!({}),
                requested_scope: vec!["worktree:read".into()],
                branch: Some("feat/pr".into()),
            },
            1_010,
        )
        .unwrap();
    let (child_task, _, _) = store
        .create_task(
            &CreateTaskParams {
                run_id: run_id.clone(),
                title: "Child".into(),
                agent_id: "Claude Code".into(),
                parent_task_id: Some(root_task.clone()),
                depends_on: vec![],
                spec: json!({}),
                requested_scope: vec!["worktree:read".into()],
                branch: Some("feat/child".into()),
            },
            1_020,
        )
        .unwrap();
    assert_eq!(
        store
            .open_pr_watch(
                "org/repo#1",
                &run_id,
                &child_task,
                "github.com",
                "org/repo",
                1,
                "aaa",
                "main",
                1_030
            )
            .unwrap_err()
            .code,
        ErrorCode::ScopeDenied
    );
    store
        .open_pr_watch(
            "org/repo#1",
            &run_id,
            &root_task,
            "github.com",
            "org/repo",
            1,
            "aaa",
            "main",
            1_040,
        )
        .unwrap();

    let r0 = store
        .reduce_pr_watch_tick(
            "org/repo#1",
            &PrPollSnapshot {
                head_oid: "aaa".into(),
                checks_pending: true,
                checks_changed: true,
                check_event_head_oid: "old-head".into(),
                conflict_changed: false,
                merge_queue_changed: false,
                review_cursor: None,
                new_comments: 0,
                merged_or_closed: None,
                rate_limit_retry_after_ms: None,
                read_error: None,
            },
            2_000,
        )
        .unwrap();
    assert!(!r0.woke);
    assert_eq!(r0.next_poll_delay_ms, PR_PENDING_CHECKS_INTERVAL_MS);

    for i in 1..=5 {
        let t = store
            .reduce_pr_watch_tick(
                "org/repo#1",
                &PrPollSnapshot {
                    head_oid: "aaa".into(),
                    checks_pending: false,
                    checks_changed: false,
                    check_event_head_oid: "aaa".into(),
                    conflict_changed: false,
                    merge_queue_changed: false,
                    review_cursor: Some(format!("c-{i}")),
                    new_comments: 1,
                    merged_or_closed: None,
                    rate_limit_retry_after_ms: None,
                    read_error: None,
                },
                2_000 + i * 1000,
            )
            .unwrap();
        assert!(t.woke);
        assert_eq!(t.comment_only_streak, i);
        assert_eq!(t.next_poll_delay_ms, PR_FULL_SWEEP_INTERVAL_MS);
    }
    let prog = store
        .reduce_pr_watch_tick(
            "org/repo#1",
            &PrPollSnapshot {
                head_oid: "bbb".into(),
                checks_pending: false,
                checks_changed: false,
                check_event_head_oid: "bbb".into(),
                conflict_changed: false,
                merge_queue_changed: false,
                review_cursor: Some("c-5".into()),
                new_comments: 0,
                merged_or_closed: None,
                rate_limit_retry_after_ms: None,
                read_error: None,
            },
            9_000,
        )
        .unwrap();
    assert!(prog.woke);
    assert_eq!(prog.comment_only_streak, 0);

    for i in 1..=10 {
        let t = store
            .reduce_pr_watch_tick(
                "org/repo#1",
                &PrPollSnapshot {
                    head_oid: "bbb".into(),
                    checks_pending: false,
                    checks_changed: false,
                    check_event_head_oid: "bbb".into(),
                    conflict_changed: false,
                    merge_queue_changed: false,
                    review_cursor: Some(format!("d-{i}")),
                    new_comments: 1,
                    merged_or_closed: None,
                    rate_limit_retry_after_ms: None,
                    read_error: None,
                },
                10_000 + i * 1000,
            )
            .unwrap();
        if i < 10 {
            assert!(t.woke && !t.paused);
        } else {
            assert!(!t.woke && t.paused);
            assert_eq!(t.pause_reason.as_deref(), Some("comment_only_limit"));
        }
    }

    store
        .open_pr_watch(
            "org/repo#2",
            &run_id,
            &root_task,
            "github.com",
            "org/repo",
            2,
            "ccc",
            "main",
            30_000,
        )
        .unwrap();
    let err_snap = PrPollSnapshot {
        head_oid: "ccc".into(),
        checks_pending: false,
        checks_changed: false,
        check_event_head_oid: "ccc".into(),
        conflict_changed: false,
        merge_queue_changed: false,
        review_cursor: None,
        new_comments: 0,
        merged_or_closed: None,
        rate_limit_retry_after_ms: Some(180_000),
        read_error: Some("502".into()),
    };
    for _ in 0..7 {
        let t = store
            .reduce_pr_watch_tick("org/repo#2", &err_snap, 31_000)
            .unwrap();
        assert!(!t.paused);
        assert_eq!(t.next_poll_delay_ms, 180_000);
    }
    let ok_snap = PrPollSnapshot {
        read_error: None,
        rate_limit_retry_after_ms: None,
        ..err_snap.clone()
    };
    assert_eq!(
        store
            .reduce_pr_watch_tick("org/repo#2", &ok_snap, 32_000)
            .unwrap()
            .consecutive_read_failures,
        0
    );
    for i in 1..=8 {
        let t = store
            .reduce_pr_watch_tick("org/repo#2", &err_snap, 33_000 + i)
            .unwrap();
        assert_eq!(t.paused, i == 8);
    }

    store
        .open_pr_watch(
            "org/repo#3",
            &run_id,
            &root_task,
            "github.com",
            "org/repo",
            3,
            "ddd",
            "main",
            40_000,
        )
        .unwrap();
    let merged = store
        .reduce_pr_watch_tick(
            "org/repo#3",
            &PrPollSnapshot {
                merged_or_closed: Some("merged".into()),
                ..ok_snap
            },
            41_000,
        )
        .unwrap();
    assert!(merged.terminated);
}

#[test]
fn r42_trigger_claim_rechecks_live_account_and_template_bounds() {
    let mut s = OrchestrationStore::open_in_memory("r42-budget").unwrap();
    let reg = TriggerRegistration {
        id: "r42-cron".into(),
        kind: "cron".into(),
        owner: "human".into(),
        project_id: "r42-project".into(),
        timezone: "UTC".into(),
        schedule: "* * * * *".into(),
        template_objective: "Check".into(),
        lead_agent: "Claude Code".into(),
        base_ref: "main".into(),
        required_credential_key: None,
    };
    s.register_automation_trigger(&reg, 100).unwrap();
    s.set_budget_policy("trigger:r42-cron", 100, None, 100)
        .unwrap();
    s.conn.execute("UPDATE automation_triggers SET config_json=json_set(config_json,'$.estimatedTurnNano','10','$.turnMode','strict') WHERE id='r42-cron'", []).unwrap();
    let run_id = match s
        .fire_cron_trigger(&reg.id, 1, false, true, true, 101)
        .unwrap()
    {
        TriggerFireOutcome::CreatedRun { run_id } => run_id,
        other => panic!("unexpected trigger outcome: {other:?}"),
    };
    // An account-conditioned policy installed after the occurrence was fired
    // requires authenticated account attribution before unattended execution.
    s.set_budget_policy("account:unverified", 100, None, 102)
        .unwrap();
    assert!(s.claim_next(103).unwrap().is_none());
    assert_eq!(
        s.query_budget_status("trigger:r42-cron")
            .unwrap()
            .reserved_nano,
        "0"
    );
    assert_eq!(s.conn.query_row("SELECT COUNT(*) FROM dispatches d JOIN tasks t ON t.id=d.task_id WHERE t.run_id=?1", [&run_id], |r|r.get::<_,i64>(0)).unwrap(), 0);
}

#[test]
fn r42_trigger_claim_retains_fire_time_turn_contract() {
    let mut s = OrchestrationStore::open_in_memory("r42-turn").unwrap();
    let reg = TriggerRegistration {
        id: "r42-turn".into(),
        kind: "cron".into(),
        owner: "human".into(),
        project_id: "r42-project".into(),
        timezone: "UTC".into(),
        schedule: "* * * * *".into(),
        template_objective: "Check".into(),
        lead_agent: "Claude Code".into(),
        base_ref: "main".into(),
        required_credential_key: None,
    };
    s.register_automation_trigger(&reg, 100).unwrap();
    s.set_budget_policy("trigger:r42-turn", 100, None, 100)
        .unwrap();
    s.conn.execute("UPDATE automation_triggers SET config_json=json_set(config_json,'$.estimatedTurnNano','10','$.turnMode','strict') WHERE id='r42-turn'", []).unwrap();
    let run = match s
        .fire_cron_trigger(&reg.id, 1, false, true, true, 101)
        .unwrap()
    {
        TriggerFireOutcome::CreatedRun { run_id } => run_id,
        other => panic!("unexpected trigger outcome: {other:?}"),
    };
    // The regular budget editor may narrow the original unattended contract,
    // but must not weaken its mode or increase its per-turn ceiling.
    let scope = format!("run:{run}");
    assert!(
        super::super::run_budget::configure(
            &mut s,
            &scope,
            100,
            &json!({"turnNano":"10","turnMode":"reserve"})
        )
        .is_err()
    );
    assert!(
        super::super::run_budget::configure(
            &mut s,
            &scope,
            100,
            &json!({"turnNano":"50","turnMode":"strict"})
        )
        .is_err()
    );
    super::super::run_budget::configure(
        &mut s,
        &scope,
        100,
        &json!({"turnNano":"5","turnMode":"strict"}),
    )
    .unwrap();
    // A live template tightening after the occurrence was created also
    // constrains admission, even if the old task's edit was valid.
    s.conn.execute("UPDATE automation_triggers SET config_json=json_set(config_json,'$.estimatedTurnNano','4') WHERE id='r42-turn'", []).unwrap();
    assert!(s.claim_next(102).unwrap().is_none());
    super::super::run_budget::configure(
        &mut s,
        &scope,
        100,
        &json!({"turnNano":"4","turnMode":"strict"}),
    )
    .unwrap();
    assert!(s.claim_next(103).unwrap().is_some());
    assert_eq!(
        s.query_budget_status("trigger:r42-turn")
            .unwrap()
            .reserved_nano,
        "4"
    );
}

#[test]
fn r42_independent_cron_budget_renews_after_original_run_settles() {
    use super::super::contract::{AuthenticatedPrincipal, CreateRunParams};
    let mut s = OrchestrationStore::open_in_memory("r42-schedule-period").unwrap();
    let (origin, _) = s
        .create_run(
            "human",
            &CreateRunParams {
                project_id: "r42-project".into(),
                base_ref: "main".into(),
                objective: "Original".into(),
                lead_agent: "Claude Code".into(),
                policy_ref: None,
            },
            100,
        )
        .unwrap();
    let reg = TriggerRegistration {
        id: format!("cron-{origin}"),
        kind: "cron".into(),
        owner: "human".into(),
        project_id: "r42-project".into(),
        timezone: "UTC".into(),
        schedule: "* * * * *".into(),
        template_objective: "Check".into(),
        lead_agent: "Claude Code".into(),
        base_ref: "main".into(),
        required_credential_key: None,
    };
    s.register_automation_trigger(&reg, 101).unwrap();
    s.conn.execute("UPDATE automation_triggers SET config_json=json_set(config_json,'$.estimatedTurnNano','10','$.turnMode','strict') WHERE id=?1", [&reg.id]).unwrap();
    let scope = format!("trigger:{}", reg.id);
    let origin_scope = format!("run:{origin}");
    s.set_budget_policy(&origin_scope, 100, Some(200), 102)
        .unwrap();
    s.set_budget_policy(&scope, 100, Some(200), 102).unwrap();
    assert!(
        s.evaluate_trigger_host_conditions_at(&reg.id, false, 103)
            .unwrap()
            .active_run_exists
    );
    s.settle_terminal_run(&origin, 104).unwrap();
    assert!(
        !s.evaluate_trigger_host_conditions_at(&reg.id, false, 200)
            .unwrap()
            .budget_ok
    );
    let owner = AuthenticatedPrincipal::desktop_human("main", 201);
    assert!(
        s.renew_budget_policy(&owner, &origin_scope, 200, 400, 100, 201)
            .is_err()
    );
    s.renew_budget_policy(&owner, &scope, 200, 400, 100, 201)
        .unwrap();
    let cond = s
        .evaluate_trigger_host_conditions_at(&reg.id, false, 202)
        .unwrap();
    assert!(cond.budget_ok && !cond.active_run_exists && cond.credentials_ok);
    let run_id = match s
        .fire_cron_trigger(
            &reg.id,
            2,
            cond.active_run_exists,
            cond.credentials_ok,
            cond.budget_ok,
            202,
        )
        .unwrap()
    {
        TriggerFireOutcome::CreatedRun { run_id } => run_id,
        other => panic!("unexpected trigger outcome: {other:?}"),
    };
    assert_eq!(s.claim_next(203).unwrap().unwrap().run_id, run_id);
    assert_eq!(s.query_budget_status(&scope).unwrap().reserved_nano, "10");
    assert_eq!(
        s.query_budget_status(&origin_scope).unwrap().reserved_nano,
        "0"
    );
}

#[test]
fn r46_explicit_credential_registration_is_persistent_and_fail_closed() {
    use crate::orchestration::{
        contract::{AuthenticatedPrincipal, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest},
        service::OrchestrationService,
        store::now_ms,
    };
    let dir = tempfile::tempdir().unwrap();
    let principal = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let svc = OrchestrationService::open_persistent(dir.path(), "credential-registration").unwrap();
    let mut input = json!({"id":"credential-cron","projectId":"project","kind":"cron","timezone":"UTC",
        "schedule":"* * * * *","templateObjective":"Check","leadAgent":"Claude Code","baseRef":"main",
        "estimatedTurnNano":"10","turnMode":"reserve","requiredCredentialKey":"provider-account"});
    let register = |id: &str, params: Value| {
        svc.execute(
            &principal,
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: id.into(),
                command: "trigger.register".into(),
                params,
            },
        )
    };
    let result = register("required", input.clone());
    assert!(result.ok, "{result:?}");
    assert_eq!(result.result.unwrap()["credentialReady"], false);
    input
        .as_object_mut()
        .unwrap()
        .remove("requiredCredentialKey");
    assert!(register("omitted", input.clone()).ok);
    assert!(
        !register(
            "false-confirmation",
            json!({"id":"credential-cron","confirmNoCredentialRequired":true})
        )
        .ok
    );
    assert!(
        !register(
            "unverified-resume",
            json!({"id":"credential-cron","enabled":true})
        )
        .ok
    );
    input["requiredCredentialKey"] = Value::Null;
    let still_required = register("preserve-null", input.clone());
    assert!(still_required.ok);
    assert_eq!(still_required.result.unwrap()["credentialReady"], false);
    input["requiredCredentialKey"] = json!(42);
    assert!(!register("malformed", input).ok);
    drop(svc);
    let reopened =
        OrchestrationService::open_persistent(dir.path(), "credential-registration").unwrap();
    reopened.commit(|s| {
        let raw: String = s.conn.query_row("SELECT config_json FROM automation_triggers WHERE id='credential-cron'", [], |r|r.get(0)).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&raw).unwrap()["requiredCredentialKey"], "provider-account");
        s.set_budget_policy("trigger:credential-cron", 100, None, now_ms())?;
        assert!(!s.evaluate_trigger_host_conditions("credential-cron", false)?.credentials_ok);
        assert_eq!(s.fire_cron_trigger("credential-cron", 1, false, true, true, now_ms())?, TriggerFireOutcome::BlockedCredentials);
        assert_eq!(s.conn.query_row("SELECT COUNT(*) FROM runs", [], |r|r.get::<_,i64>(0)).unwrap(), 0);
        // Historical malformed requirements are also fail-closed, not treated as absent.
        s.conn.execute("UPDATE automation_triggers SET config_json=json_set(config_json,'$.requiredCredentialKey',7) WHERE id='credential-cron'", []).unwrap();
        assert!(!s.evaluate_trigger_host_conditions("credential-cron", false)?.credentials_ok);
        assert_eq!(s.fire_cron_trigger("credential-cron", 2, false, true, true, now_ms())?, TriggerFireOutcome::BlockedCredentials);
        Ok(())
    }).unwrap();
}
