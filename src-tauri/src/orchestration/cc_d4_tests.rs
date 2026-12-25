//! TASK-02 / D4 tests: single-slot A/B rotation across isolated worktrees using real `taomni-cli`
//! over Linux UDS, verifying BOTH early answer (before idle) and late answer (after idle) with
//! resident same-process delivery and explicit `--resume` delivery.

use super::tests::{recv_until, write_fake_cc_script};
use super::*;
use crate::orchestration::contract::{
    AnswerQuestionParams, CreateRunParams, CreateTaskParams, PrincipalRole, WorkerDoneParams,
    WorkerOutcome,
};
use crate::orchestration::service::{OrchestrationClient, OrchestrationService};
use crate::orchestration::store::now_ms;
use std::path::Path;
use std::sync::Arc;

fn setup_two_task_single_slot(
    profile: &Path,
    generation: &str,
) -> (
    Arc<OrchestrationService>,
    OrchestrationClient,
    String,
    String,
) {
    let service = Arc::new(OrchestrationService::open_persistent(profile, generation).unwrap());
    let client = OrchestrationClient::new(service.clone());
    assert!(client.start_listener().unwrap());
    let (task_a, task_b) = service
        .commit(|store| {
            store.set_max_concurrent_slots(1);
            let (run_id, _) = store.create_run(
                "human",
                &CreateRunParams {
                    project_id: "proj-d4".into(),
                    base_ref: "main".into(),
                    objective: "Verify D4 single-slot rotation".into(),
                    lead_agent: "Claude Code".into(),
                    policy_ref: None,
                },
                now_ms(),
            )?;
            let (a, _, _) = store.create_task(
                &CreateTaskParams {
                    run_id: run_id.clone(),
                    title: "Task A".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({}),
                    requested_scope: vec!["worktree:read".into()],
                    branch: Some("agent/a".into()),
                },
                now_ms(),
            )?;
            let (b, _, _) = store.create_task(
                &CreateTaskParams {
                    run_id,
                    title: "Task B".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({}),
                    requested_scope: vec!["worktree:read".into()],
                    branch: Some("agent/b".into()),
                },
                now_ms(),
            )?;
            Ok((a, b))
        })
        .unwrap();
    (service, client, task_a, task_b)
}

#[tokio::test]
#[ignore = "requires TAOMNI_QA_CLI binary and Linux UDS"]
async fn d4_early_answer_holds_slot_runs_b_first_then_resumes_a_once() {
    let cli = std::env::var("TAOMNI_QA_CLI").expect("set TAOMNI_QA_CLI");
    let root = tempfile::tempdir().unwrap();
    let (wt_a, wt_b, profile) = (
        root.path().join("wt-a"),
        root.path().join("wt-b"),
        root.path().join("profile"),
    );
    std::fs::create_dir_all(&wt_a).unwrap();
    std::fs::create_dir_all(&wt_b).unwrap();
    let script = write_fake_cc_script(root.path());
    let (service, client, task_a, task_b) = setup_two_task_single_slot(&profile, "gen-d4-early");

    let mut peak_slots = 0usize;
    let check_slots = |peak: &mut usize| {
        let active = service.commit(|s| s.active_slot_count()).unwrap();
        *peak = (*peak).max(active);
        active
    };

    // 1) Claim Task A (slot 1/1).
    let claim_a = service
        .commit(|s| {
            let c = s.claim_next(now_ms())?.expect("claim A");
            s.mark_dispatch_active(&c.dispatch_id, now_ms())?;
            Ok(c)
        })
        .unwrap();
    assert_eq!(claim_a.task_id, task_a);
    assert_eq!(check_slots(&mut peak_slots), 1);

    let lease_a = service
        .leases
        .issue(
            "worker-a",
            PrincipalRole::Worker,
            service.generation(),
            service.instance_id(),
            Some(claim_a.run_id.clone()),
            Some(claim_a.dispatch_id.clone()),
            claim_a.epoch as u64,
            "cli",
            now_ms(),
        )
        .unwrap();
    let lease_a_file = root.path().join("lease_a.txt");
    std::fs::write(&lease_a_file, &lease_a.token).unwrap();

    let actor_a = CcActor::spawn(CcLaunchPlan {
        binary: script.to_string_lossy().into_owned(),
        worktree_cwd: wt_a.clone(),
        attempt_epoch: claim_a.epoch as u64,
        context_generation: 1,
        resume_session_id: None,
        permission_prompts_host: true,
        restricted: true,
        extra_args: vec![],
        proxy_url: None,
        extra_env: vec![
            ("FAKE_CC_SESSION_ID".into(), "cc-sess-task-a".into()),
            ("TAOMNI_QA_CLI".into(), cli.clone()),
            (
                "TAOMNI_PROFILE_DIR".into(),
                profile.to_string_lossy().into_owned(),
            ),
            ("TEST_TASK_ID".into(), task_a.clone()),
            ("TEST_DISPATCH_ID".into(), claim_a.dispatch_id.clone()),
            (
                "TEST_LEASE_FILE".into(),
                lease_a_file.to_string_lossy().into_owned(),
            ),
        ],
    })
    .await
    .unwrap();
    let mut rx_a = actor_a.subscribe();

    // A asks via real CLI and holds a native permission prompt.
    actor_a.submit_prompt("ASK_AND_PERM:1").await.unwrap();
    let _ = recv_until(&mut rx_a, |e| {
        matches!(e, AdapterEvent::RequiresAction { .. })
    })
    .await;
    assert_eq!(check_slots(&mut peak_slots), 1);
    assert!(
        service
            .commit(|s| s.claim_next(now_ms()))
            .unwrap()
            .is_none()
    );

    // Early answer BEFORE A finishes turn -> wake pending_idle, slot still held.
    let qid = client.subscribe("main").unwrap().questions[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let early = service
        .commit(|s| {
            Ok(s.answer_question(
                "human",
                &AnswerQuestionParams {
                    question_id: qid,
                    dispatch_id: claim_a.dispatch_id.clone(),
                    revision: "1".into(),
                    body: "Use strict v2 schema".into(),
                },
                now_ms(),
            )?
            .0)
        })
        .unwrap();
    assert_eq!(early["wake"], "pending_idle");
    assert_eq!(check_slots(&mut peak_slots), 1);

    // Resolve permission -> A hits real `result` -> slot released and A enqueued.
    let hold_key = actor_a.pending_permissions()[0].key.clone();
    actor_a
        .answer_permission(
            &hold_key,
            PermissionDecision::AllowOnce {
                updated_input: None,
            },
        )
        .await
        .unwrap();
    let _ = recv_until(&mut rx_a, |e| {
        matches!(e, AdapterEvent::ForegroundEnded { .. })
    })
    .await;
    let enqueued = service
        .commit(|s| Ok(s.on_provider_idle(&claim_a.dispatch_id, now_ms())?.0))
        .unwrap();
    assert!(enqueued);
    assert_eq!(check_slots(&mut peak_slots), 0);

    // 2) B was already queued -> B runs first in its own worktree and settles via real CLI.
    let claim_b = service
        .commit(|s| {
            let c = s.claim_next(now_ms())?.expect("claim B first");
            s.mark_dispatch_active(&c.dispatch_id, now_ms())?;
            Ok(c)
        })
        .unwrap();
    assert_eq!(claim_b.task_id, task_b);
    assert!(!claim_b.resumed);
    assert_eq!(check_slots(&mut peak_slots), 1);

    let lease_b = service
        .leases
        .issue(
            "worker-b",
            PrincipalRole::Worker,
            service.generation(),
            service.instance_id(),
            Some(claim_b.run_id.clone()),
            Some(claim_b.dispatch_id.clone()),
            claim_b.epoch as u64,
            "cli",
            now_ms(),
        )
        .unwrap();
    let lease_b_file = root.path().join("lease_b.txt");
    std::fs::write(&lease_b_file, &lease_b.token).unwrap();

    let actor_b = CcActor::spawn(CcLaunchPlan {
        binary: script.to_string_lossy().into_owned(),
        worktree_cwd: wt_b.clone(),
        attempt_epoch: claim_b.epoch as u64,
        context_generation: 1,
        resume_session_id: None,
        permission_prompts_host: true,
        restricted: true,
        extra_args: vec![],
        proxy_url: None,
        extra_env: vec![
            ("FAKE_CC_SESSION_ID".into(), "cc-sess-task-b".into()),
            ("TAOMNI_QA_CLI".into(), cli.clone()),
            (
                "TAOMNI_PROFILE_DIR".into(),
                profile.to_string_lossy().into_owned(),
            ),
            ("TEST_TASK_ID".into(), task_b.clone()),
            ("TEST_DISPATCH_ID".into(), claim_b.dispatch_id.clone()),
            ("TEST_TASK_REVISION".into(), "2".into()),
            (
                "TEST_LEASE_FILE".into(),
                lease_b_file.to_string_lossy().into_owned(),
            ),
        ],
    })
    .await
    .unwrap();
    let mut rx_b = actor_b.subscribe();
    actor_b.submit_prompt("DO_B_AND_DONE").await.unwrap();
    let _ = recv_until(&mut rx_b, |e| {
        matches!(e, AdapterEvent::ForegroundEnded { .. })
    })
    .await;
    assert!(actor_b.stop().await.confirmed_exited);
    service
        .commit(|s| s.confirm_stop(&claim_b.dispatch_id, now_ms()).map(|_| ()))
        .unwrap();
    assert!(wt_b.join("b_ran.txt").exists() && !wt_a.join("b_ran.txt").exists());
    assert_eq!(check_slots(&mut peak_slots), 0);

    // 3) A resumes on epoch 2 and receives answer once on same session via explicit --resume.
    let resumed_a = service
        .commit(|s| s.claim_next(now_ms()))
        .unwrap()
        .expect("resume A");
    assert_eq!(resumed_a.dispatch_id, claim_a.dispatch_id);
    assert!(resumed_a.resumed && resumed_a.epoch == 2);
    assert_eq!(check_slots(&mut peak_slots), 1);

    let rev_a: i64 = service
        .commit(|s| {
            s.conn
                .query_row("SELECT revision FROM tasks WHERE id = ?1", [&task_a], |r| {
                    r.get(0)
                })
                .map_err(|e| crate::orchestration::scheduler::store_err("rev a", e))
        })
        .unwrap();
    let lease_a2 = service
        .leases
        .issue(
            "worker-a",
            PrincipalRole::Worker,
            service.generation(),
            service.instance_id(),
            Some(claim_a.run_id.clone()),
            Some(claim_a.dispatch_id.clone()),
            resumed_a.epoch as u64,
            "cli",
            now_ms(),
        )
        .unwrap();
    std::fs::write(&lease_a_file, &lease_a2.token).unwrap();
    assert!(actor_a.stop().await.confirmed_exited);

    let actor_a2 = CcActor::spawn(CcLaunchPlan {
        binary: script.to_string_lossy().into_owned(),
        worktree_cwd: wt_a.clone(),
        attempt_epoch: resumed_a.epoch as u64,
        context_generation: 2,
        resume_session_id: Some("cc-sess-task-a".into()),
        permission_prompts_host: true,
        restricted: true,
        extra_args: vec![],
        proxy_url: None,
        extra_env: vec![
            ("TAOMNI_QA_CLI".into(), cli),
            (
                "TAOMNI_PROFILE_DIR".into(),
                profile.to_string_lossy().into_owned(),
            ),
            ("TEST_TASK_ID".into(), task_a),
            ("TEST_DISPATCH_ID".into(), claim_a.dispatch_id.clone()),
            ("TEST_TASK_REVISION".into(), rev_a.to_string()),
            (
                "TEST_LEASE_FILE".into(),
                lease_a_file.to_string_lossy().into_owned(),
            ),
        ],
    })
    .await
    .unwrap();
    let mut rx_a2 = actor_a2.subscribe();
    actor_a2
        .submit_prompt("ANSWER:Use strict v2 schema")
        .await
        .unwrap();
    let end_a2 = recv_until(&mut rx_a2, |e| {
        matches!(e, AdapterEvent::ForegroundEnded { .. })
    })
    .await;
    assert_eq!(end_a2.session_ref, "cc-sess-task-a");
    assert_eq!(
        actor_a2.verify_resume_session().await.unwrap(),
        ResumeOutcome::Resumed
    );
    assert!(actor_a2.stop().await.confirmed_exited);
    service
        .commit(|s| s.confirm_stop(&claim_a.dispatch_id, now_ms()).map(|_| ()))
        .unwrap();

    let lines: Vec<String> = std::fs::read_to_string(wt_a.join("received_answers.log"))
        .unwrap()
        .lines()
        .map(ToOwned::to_owned)
        .collect();
    assert_eq!(lines, vec!["cc-sess-task-a|Use strict v2 schema"]);
    assert!(peak_slots <= 1);
    assert_eq!(check_slots(&mut peak_slots), 0);
    client.shutdown();
    assert!(!profile.join("orchestration.discovery.json").exists());
}

#[tokio::test]
#[ignore = "requires TAOMNI_QA_CLI binary and Linux UDS"]
async fn d4_late_answer_rotates_b_then_delivers_once_on_same_resident_process() {
    let cli = std::env::var("TAOMNI_QA_CLI").expect("set TAOMNI_QA_CLI");
    let root = tempfile::tempdir().unwrap();
    let (wt_a, profile) = (root.path().join("wt-a"), root.path().join("profile"));
    std::fs::create_dir_all(&wt_a).unwrap();
    let script = write_fake_cc_script(root.path());
    let (service, client, task_a, task_b) = setup_two_task_single_slot(&profile, "gen-d4-late");

    let claim_a = service
        .commit(|s| {
            let c = s.claim_next(now_ms())?.unwrap();
            s.mark_dispatch_active(&c.dispatch_id, now_ms())?;
            Ok(c)
        })
        .unwrap();
    assert_eq!(claim_a.task_id, task_a);
    let lease_a = service
        .leases
        .issue(
            "worker-a",
            PrincipalRole::Worker,
            service.generation(),
            service.instance_id(),
            Some(claim_a.run_id.clone()),
            Some(claim_a.dispatch_id.clone()),
            claim_a.epoch as u64,
            "cli",
            now_ms(),
        )
        .unwrap();
    let lease_a_file = root.path().join("lease_a.txt");
    std::fs::write(&lease_a_file, &lease_a.token).unwrap();

    let actor_a = CcActor::spawn(CcLaunchPlan {
        binary: script.to_string_lossy().into_owned(),
        worktree_cwd: wt_a.clone(),
        attempt_epoch: 1,
        context_generation: 1,
        resume_session_id: None,
        permission_prompts_host: true,
        restricted: true,
        extra_args: vec![],
        proxy_url: None,
        extra_env: vec![
            ("FAKE_CC_SESSION_ID".into(), "cc-sess-resident-a".into()),
            ("TAOMNI_QA_CLI".into(), cli),
            (
                "TAOMNI_PROFILE_DIR".into(),
                profile.to_string_lossy().into_owned(),
            ),
            ("TEST_DISPATCH_ID".into(), claim_a.dispatch_id.clone()),
            (
                "TEST_LEASE_FILE".into(),
                lease_a_file.to_string_lossy().into_owned(),
            ),
        ],
    })
    .await
    .unwrap();
    let pid_a = actor_a.pid().unwrap();
    let mut rx_a = actor_a.subscribe();
    actor_a.submit_prompt("ASK_LATE:1").await.unwrap();
    let _ = recv_until(&mut rx_a, |e| {
        matches!(e, AdapterEvent::ForegroundEnded { .. })
    })
    .await;
    assert!(
        !service
            .commit(|s| Ok(s.on_provider_idle(&claim_a.dispatch_id, now_ms())?.0))
            .unwrap()
    );

    // B claims slot and finishes.
    let claim_b = service
        .commit(|s| {
            let c = s.claim_next(now_ms())?.unwrap();
            s.mark_dispatch_active(&c.dispatch_id, now_ms())?;
            Ok(c)
        })
        .unwrap();
    assert_eq!(claim_b.task_id, task_b);
    service
        .commit(|s| {
            s.worker_done(
                &WorkerDoneParams {
                    task_id: task_b.clone(),
                    dispatch_id: claim_b.dispatch_id.clone(),
                    revision: "2".into(),
                    outcome: WorkerOutcome::Succeeded,
                    evidence_refs: vec![],
                },
                now_ms(),
            )?;
            s.confirm_stop(&claim_b.dispatch_id, now_ms())?;
            Ok(())
        })
        .unwrap();

    // Late answer arrives AFTER A is idle -> enqueued immediately, delivered on SAME resident PID/session.
    let qid = client.subscribe("main").unwrap().questions[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let ans = service
        .commit(|s| {
            Ok(s.answer_question(
                "human",
                &AnswerQuestionParams {
                    question_id: qid,
                    dispatch_id: claim_a.dispatch_id.clone(),
                    revision: "1".into(),
                    body: "Proceed with fallback".into(),
                },
                now_ms(),
            )?
            .0)
        })
        .unwrap();
    assert_eq!(ans["wake"], "queued");

    let resumed_a = service.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    assert_eq!(resumed_a.dispatch_id, claim_a.dispatch_id);
    assert!(resumed_a.resumed);

    actor_a
        .submit_prompt("ANSWER_RESIDENT:Proceed with fallback")
        .await
        .unwrap();
    let end = recv_until(&mut rx_a, |e| {
        matches!(e, AdapterEvent::ForegroundEnded { .. })
    })
    .await;
    assert_eq!(end.session_ref, "cc-sess-resident-a");
    assert!(actor_a.stop().await.confirmed_exited);

    let log = std::fs::read_to_string(wt_a.join("received_answers.log")).unwrap();
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        vec![format!(
            "resident|{pid_a}|cc-sess-resident-a|Proceed with fallback"
        )]
    );
    client.shutdown();
}
