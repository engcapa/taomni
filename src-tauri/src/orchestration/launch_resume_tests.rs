//! Legal same-attempt resume and a controlled local transport only. No
//! provider executable, checkout creation, OS exit or network is implied.
use super::*;
use crate::orchestration::{
    contract::{AnswerQuestionParams, AskQuestionParams, CreateRunParams, CreateTaskParams},
    resume_enqueue::ResumeEnqueue,
};
use rusqlite::params;
use serde_json::json;
use tokio::sync::mpsc;

struct Fixture {
    service: Arc<OrchestrationService>,
    next: ClaimedDispatch,
    original: ResumeEnqueue,
    epoch: u64,
}

fn fixture(agent: &str, checkout: bool) -> Fixture {
    let service = Arc::new(OrchestrationService::open_in_memory("resume-enqueue").unwrap());
    let epoch = service.capture_request_epoch(COMMAND).unwrap();
    let (next, original) = service
        .commit(|s| {
            let now = now_ms();
            let run = s
                .create_run(
                    "desktop-human",
                    &CreateRunParams {
                        project_id: "fixture".into(),
                        base_ref: "main".into(),
                        objective: "answer fixture".into(),
                        lead_agent: agent.into(),
                        policy_ref: None,
                    },
                    now,
                )?
                .0;
            s.create_task(
                &CreateTaskParams {
                    run_id: run,
                    title: "read only".into(),
                    agent_id: agent.into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({}),
                    requested_scope: vec!["worktree:read".into()],
                    branch: None,
                },
                now,
            )?;
            let old = s.claim_next(now)?.unwrap();
            s.mark_dispatch_active(&old.dispatch_id, now)?;
            if checkout {
                // Exact database ownership fixture, like ordinary provisioning
                // or race adoption. Actual owned ID differs from reserved slot.
                s.conn.execute(
                    "INSERT INTO worktrees
                     (id,run_id,task_id,repo_root,worktree_path,branch,base_commit,
                      owner_dispatch_id,setup_digest,quarantined,created_at)
                     VALUES (?1,?2,?3,'/fixture/repo','/fixture/checkout','attempt/fixture',?4,?5,NULL,0,?6)",
                    params![format!("wt-{}",old.dispatch_id),old.run_id,old.task_id,"a".repeat(40),old.dispatch_id,now],
                ).unwrap();
            }
            let (qid, _) = s.ask_question(
                &AskQuestionParams {
                    dispatch_id: old.dispatch_id.clone(),
                    question_id: None,
                    body: "fixture question".into(),
                    allowed_responders: vec!["human".into()],
                    deadline_ms: None,
                },
                now,
            )?;
            s.answer_question(
                "human",
                &AnswerQuestionParams {
                    dispatch_id: old.dispatch_id.clone(),
                    question_id: qid,
                    revision: "1".into(),
                    body: "fixture answer".into(),
                },
                now,
            )?;
            s.on_provider_idle(&old.dispatch_id, now)?;
            let next = s.claim_next(now)?.unwrap();
            assert!(next.resumed);
            assert_eq!(next.dispatch_id, old.dispatch_id);
            assert_eq!(next.attempt_seq, old.attempt_seq);
            assert_eq!(next.epoch, old.epoch + 1);
            let original = ResumeEnqueue::capture(s, &next, now).unwrap();
            original.verify(s, now)?;
            // Exact launch writer transition preceding provider preparation.
            assert_eq!(
                s.conn.execute(
                    "UPDATE question_wakes SET status='delivering' WHERE dispatch_id=?1 AND status='queued'",
                    [&next.dispatch_id],
                ).unwrap(),
                1
            );
            Ok((next, original))
        })
        .unwrap();
    Fixture {
        service,
        next,
        original,
        epoch,
    }
}

fn state(s: &OrchestrationService, c: &ClaimedDispatch) -> serde_json::Value {
    s.with_store(|s| {
        let raw: String = s.conn.query_row(
            "SELECT json_array(d.state,d.epoch,d.slot_held,t.state,t.active_dispatch_id,w.status)
             FROM dispatches d JOIN tasks t ON t.id=d.task_id
             JOIN question_wakes w ON w.dispatch_id=d.id WHERE d.id=?1",
            [&c.dispatch_id],|r|r.get(0),
        ).map_err(|e|e.to_string())?;
        serde_json::from_str(&raw).map_err(|e| e.to_string())
    })
    .unwrap()
}

fn fence(service: &OrchestrationService, claim: &ClaimedDispatch) {
    let epoch = service.capture_request_epoch("worker.abandon").unwrap();
    service
        .commit_admitted("worker.abandon", epoch, |s| {
            s.abandon_dispatch(&claim.dispatch_id, now_ms())
        })
        .unwrap();
}

#[tokio::test]
async fn r3116_fence_before_generic_resumed_enqueue_rejects_original_answer() {
    for (agent, method) in [("Codex", "turn/start"), ("Claude Code", "user")] {
        let Fixture {
            service,
            next,
            original,
            epoch,
        } = fixture(agent, true);
        claimed_scope(service.clone(), epoch, Some(original), async {
            assert!(unsubmitted());
            let (tx, mut rx) = mpsc::unbounded_channel();
            fence(&service, &next);
            assert_eq!(
                state(&service, &next),
                json!([
                    "fenced",
                    next.epoch,
                    1,
                    "failed",
                    next.dispatch_id,
                    "delivery_unknown"
                ])
            );
            let before = state(&service, &next);
            let error = enqueue(method, || {
                tx.send("ANSWER:fixture").unwrap();
                Ok(())
            })
            .unwrap_err();
            assert_eq!(error.code, super::super::contract::ErrorCode::Conflict);
            assert!(rx.try_recv().is_err());
            assert!(unsubmitted());
            assert_eq!(state(&service, &next), before);
        })
        .await;
    }
}

#[tokio::test]
async fn r3117_original_enqueue_before_fence_remains_in_flight_fact() {
    let Fixture {
        service,
        next,
        original,
        epoch,
    } = fixture("Codex", true);
    claimed_scope(service.clone(), epoch, Some(original), async {
        let (tx, mut rx) = mpsc::unbounded_channel();
        enqueue("turn/start", || {
            tx.send("ANSWER:fixture").unwrap();
            Ok(())
        })
        .unwrap();
        assert!(!unsubmitted());
        fence(&service, &next);
        // Enqueue was valid when admitted. Preserve its factual status;
        // do not synthesize an ACK or pretend it never reached the channel.
        assert_eq!(rx.try_recv().unwrap(), "ANSWER:fixture");
        assert!(!unsubmitted());
        assert_eq!(state(&service, &next)[5], "delivery_unknown");
    })
    .await;
}

#[tokio::test]
async fn r3118_original_attempt_and_grant_checkout_scope_drift_denies_prompt() {
    for change in [
        "dispatch_epoch",
        "attempt",
        "slot",
        "pointer",
        "grant_revoked",
        "grant_version",
        "checkout_quarantined",
        "reserved_checkout",
        "checkout_replaced",
    ] {
        let Fixture {
            service,
            next,
            original,
            epoch,
        } = fixture("Codex", true);
        // Explicit stale/corrupt witness controls from a genuine earlier
        // claim, not described as legal user commands or new authority.
        service
            .commit(|s| {
                let d = &next.dispatch_id;
                match change {
                    "dispatch_epoch" => s.conn.execute(
                        "UPDATE dispatches SET epoch=epoch+1 WHERE id=?1",
                        [d],
                    ),
                    "attempt" => s.conn.execute(
                        "UPDATE dispatches SET attempt_seq=attempt_seq+1 WHERE id=?1",
                        [d],
                    ),
                    "slot" => s.conn.execute("UPDATE dispatches SET slot_held=0 WHERE id=?1", [d]),
                    "pointer" => s.conn.execute(
                        "UPDATE tasks SET active_dispatch_id=NULL WHERE active_dispatch_id=?1",
                        [d],
                    ),
                    "grant_revoked" => s.conn.execute(
                        "UPDATE grants SET revoked_at=?2 WHERE dispatch_id=?1",
                        params![d,now_ms()],
                    ),
                    "grant_version" => s.conn.execute(
                        "UPDATE grants SET resource_version='v2' WHERE dispatch_id=?1",
                        [d],
                    ),
                    "checkout_quarantined" => s.conn.execute(
                        "UPDATE worktrees SET quarantined=1 WHERE owner_dispatch_id=?1",
                        [d],
                    ),
                    "reserved_checkout" => s.conn.execute(
                        "UPDATE dispatches SET worktree_id='other-reservation' WHERE id=?1",
                        [d],
                    ),
                    "checkout_replaced" => s.conn.execute(
                        "UPDATE worktrees SET worktree_path='/fixture/other' WHERE owner_dispatch_id=?1",
                        [d],
                    ),
                    _ => unreachable!(),
                }.unwrap();
                Ok(())
            })
            .unwrap();
        claimed_scope(service.clone(), epoch, Some(original), async {
            let (tx, mut rx) = mpsc::unbounded_channel();
            assert!(
                enqueue("turn/start", || {
                    tx.send("ANSWER:fixture").unwrap();
                    Ok(())
                })
                .is_err(),
                "{change}"
            );
            assert!(rx.try_recv().is_err(), "{change}");
            assert!(unsubmitted(), "{change}");
        })
        .await;
    }
}

#[tokio::test]
async fn r3119_healthy_original_resume_with_or_without_checkout_and_existing_scope_controls() {
    for checkout in [false, true] {
        let Fixture {
            service,
            next,
            original,
            epoch,
        } = fixture("Codex", checkout);
        claimed_scope(service.clone(), epoch, Some(original), async {
            enqueue("initialize", || Ok(())).unwrap();
            assert!(unsubmitted());
            let (tx, mut rx) = mpsc::unbounded_channel();
            enqueue("turn/start", || {
                tx.send("ANSWER:fixture").unwrap();
                Ok(())
            })
            .unwrap();
            assert_eq!(rx.try_recv().unwrap(), "ANSWER:fixture");
            assert!(!unsubmitted());
            assert_eq!(state(&service, &next)[5], "delivering");
        })
        .await;
        // The distinct standalone/unbound scope retains the old admission
        // contract. This does not grant an attempt or invoke a provider.
        scope(service, epoch, async {
            enqueue("session/prompt", || Ok(())).unwrap();
            assert!(!unsubmitted());
        })
        .await;
    }
}

#[tokio::test]
async fn r3120_missing_original_resume_proof_and_changed_vault_are_denied() {
    for reason in ["proof", "vault_locked", "vault_epoch_changed"] {
        let Fixture {
            service,
            mut next,
            original,
            epoch,
        } = fixture("Claude Code", false);
        let original = if reason == "proof" {
            next.epoch += 1;
            service
                .with_store(|s| Ok(ResumeEnqueue::capture(s, &next, now_ms()).unwrap()))
                .unwrap()
        } else {
            original
        };
        if reason != "proof" {
            service.on_vault_locked(now_ms()).unwrap();
            if reason == "vault_epoch_changed" {
                service.on_vault_unlocked();
            }
        }
        claimed_scope(service, epoch, Some(original), async {
            assert!(enqueue::<()>("user", || panic!("no enqueue")).is_err());
            assert!(unsubmitted());
            // Cleanup remains allowed and is not a prompt submission.
            enqueue("turn/interrupt", || Ok(())).unwrap();
            assert!(unsubmitted());
        })
        .await;
    }
}
