//! No command, real namespace, network listener, credential or filesystem.
use super::*;
use crate::orchestration::{
    launch_admission, service::OrchestrationService, supervisor::SupervisorConfig,
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[tokio::test]
async fn r2562_each_invocation_needs_its_own_result_and_original_authority() {
    let calls = Arc::new(AtomicUsize::new(0));
    let allowed = Arc::new(AtomicBool::new(true));
    let limit = Duration::from_secs(10);
    let run = |success, revoke| {
        let current = allowed.clone();
        let check = allowed.clone();
        let count = calls.clone();
        bounded(
            limit,
            move || current.load(Ordering::Acquire),
            move |live| {
                count.fetch_add(1, Ordering::AcqRel);
                assert!(live());
                if revoke {
                    check.store(false, Ordering::Release);
                    assert!(!live());
                }
                success
            },
        )
    };
    run(true, false).await.unwrap();
    assert!(run(false, false).await.is_err());
    assert!(run(true, true).await.is_err());
    assert!(run(true, false).await.is_err());
    assert_eq!(calls.load(Ordering::Acquire), 3);
}

#[tokio::test]
async fn r2563_dropped_wait_cancels_in_flight_checks_and_never_accepts_late_success() {
    let (started, ready) = tokio::sync::oneshot::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let (observed, done) = tokio::sync::oneshot::channel();
    let limit = Duration::from_secs(10);
    let task = tokio::spawn(bounded(
        limit,
        || true,
        move |live| {
            started.send(()).unwrap();
            wait.recv_timeout(limit).unwrap();
            observed.send(live()).unwrap();
            true
        },
    ));
    ready.await.unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    release.send(()).unwrap();
    assert!(!done.await.unwrap());
    assert!(
        bounded(
            Duration::from_millis(5),
            || true,
            |live| {
                let stop = std::time::Instant::now() + Duration::from_secs(2);
                while live() && std::time::Instant::now() < stop {
                    std::thread::sleep(Duration::from_millis(1));
                }
                true
            }
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn r2563_supervisor_stop_returns_to_the_claim_owner_before_the_probe_finishes() {
    let stop = CancellationToken::new();
    let cancel = stop.clone();
    let (entered, ready) = tokio::sync::oneshot::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let (observed, done) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(async move {
        launch_admission::with_supervisor_stop(&cancel, async {
            let blocked = bounded(
                Duration::from_secs(15),
                || true,
                move |live| {
                    entered.send(()).unwrap();
                    wait.recv_timeout(Duration::from_secs(10)).unwrap();
                    observed.send(live()).unwrap();
                    true
                },
            )
            .await;
            // The owner can run the normal failure branch; it was not aborted.
            blocked.is_err()
        })
        .await
    });
    ready.await.unwrap();
    stop.cancel();
    assert!(
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap()
    );
    release.send(()).unwrap();
    assert!(!done.await.unwrap());
}

const SCOPE: &str = r#"["worktree:read"]"#;
fn seed(s: &OrchestrationStore, expires: i64) -> ClaimedDispatch {
    s.conn
        .execute_batch(
            "INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,
            policy_version,state,created_at)
            VALUES('r','project','main','review','desktop-human','Codex','v1','active',1);
         INSERT INTO tasks(id,run_id,title,agent_id,role,branch,spec_json,requested_scope_json,
            state,active_dispatch_id,attempt_count,revision,created_at,updated_at)
            VALUES('t','r','review','Codex','worker','task/review','{}','[\"worktree:read\"]',
            'running','d',1,2,1,2);
         INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,
            grant_set_id,epoch,state,slot_held,created_at)
            VALUES('d','t',1,'Codex','local','wt','g',1,'starting',1,2);",
        )
        .unwrap();
    s.conn
        .execute(
            "INSERT INTO grants(id,run_id,dispatch_id,resource_version,actions_json,labels_json,
            destinations_json,epoch,expires_at,created_at)
            VALUES('g','r','d','v1',?1,'[\"internal\"]','[\"local:workspace\"]',1,?2,2)",
            params![SCOPE, expires],
        )
        .unwrap();
    ClaimedDispatch {
        dispatch_id: "d".into(),
        task_id: "t".into(),
        run_id: "r".into(),
        attempt_seq: 1,
        epoch: 1,
        resumed: false,
    }
}

fn attempt(claim: &ClaimedDispatch) -> Attempt<'_> {
    Attempt {
        claim,
        role: "worker",
        agent: "Codex",
        spec: "{}",
        scope: SCOPE,
    }
}

#[test]
fn r2564_fresh_and_resumed_checks_bind_the_current_task_attempt_and_grant() {
    let s = OrchestrationStore::open_in_memory("admission").unwrap();
    let first = seed(&s, 500);
    let request = attempt(&first);
    let original = request.binding(&s, 100).unwrap();
    assert!(request.binding(&s, 500).is_err());
    s.conn
        .execute("UPDATE grants SET expires_at=450", [])
        .unwrap();
    assert_ne!(request.binding(&s, 100).unwrap(), original);
    s.conn
        .execute("UPDATE dispatches SET state='active',epoch=2", [])
        .unwrap();
    assert!(request.binding(&s, 101).is_err());
    let next = ClaimedDispatch {
        epoch: 2,
        resumed: true,
        ..first
    };
    let request = attempt(&next);
    let resumed = request.binding(&s, 102).unwrap();
    s.conn
        .execute("UPDATE tasks SET revision=revision+1", [])
        .unwrap();
    assert_ne!(request.binding(&s, 102).unwrap(), resumed);
    for change in [
        "UPDATE dispatches SET slot_held=0",
        "UPDATE dispatches SET epoch=3",
        "UPDATE dispatches SET attempt_seq=2",
        "UPDATE dispatches SET fenced_at=103",
        "UPDATE tasks SET agent_id='Claude Code'",
        "UPDATE tasks SET role='coordinator'",
        "UPDATE tasks SET requested_scope_json='[\"worktree:write\"]'",
        "UPDATE tasks SET spec_json='{\"modelId\":\"other\"}'",
        "UPDATE tasks SET active_dispatch_id=NULL",
        "UPDATE runs SET state='paused'",
        "UPDATE grants SET revoked_at=103",
        "UPDATE grants SET actions_json='[\"worktree:write\"]'",
        "INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,
            owner_dispatch_id,quarantined,created_at)
            VALUES('wt','r','t','repo','work','branch','base','d',1,1)",
    ] {
        s.conn.execute_batch("SAVEPOINT changed").unwrap();
        s.conn.execute(change, []).unwrap();
        assert!(request.binding(&s, 104).is_err(), "{change}");
        s.conn
            .execute_batch("ROLLBACK TO changed; RELEASE changed")
            .unwrap();
    }
    request.binding(&s, 104).unwrap();
}

#[tokio::test]
async fn r2565_no_primary_writer_cannot_issue_a_managed_launch_or_resume_lease() {
    let host = Arc::new(OrchestrationService::open_in_memory("lease").unwrap());
    assert!(!host.is_primary_writer());
    let runtime = OrchestrationSupervisor::new(
        host.clone(),
        SupervisorConfig {
            claude_binary: String::new(),
            cli_binary: None,
            worktree_base_dir: Default::default(),
            default_repo_root: None,
            proxy_url: None,
        },
    );
    let first = seed(&host.store_guard().unwrap(), i64::MAX);
    launch_admission::scope(host.clone(), host.vault_epoch(), async {
        let check = |c| runtime.issue_launch_lease(c, "worker", "Codex", SCOPE, "{}");
        let blocked = check(&first).await.err().expect("initial lease");
        assert_eq!(blocked.message_key, "orch.error.sandboxUnverified");
        let unsupported = runtime
            .issue_launch_lease(&first, "worker", "mystery-agent-xyz", SCOPE, "{}")
            .await
            .err()
            .expect("unsupported provider");
        assert_eq!(unsupported.code, ErrorCode::InvalidInput);
        host.store_guard()
            .unwrap()
            .conn
            .execute("UPDATE dispatches SET state='active',epoch=2", [])
            .unwrap();
        let next = ClaimedDispatch {
            epoch: 2,
            resumed: true,
            ..first.clone()
        };
        let blocked = check(&next).await.err().expect("resume lease");
        assert_eq!(blocked.message_key, "orch.error.sandboxUnverified");
        assert_eq!(host.leases.revoke_all(), 0);
        assert!(launch_admission::before_spawn() && launch_admission::unsubmitted());
    })
    .await;
}
