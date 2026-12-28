//! Real Windows process, job, LPAC, private SQLite, Windows pipe and
//! supervisor. The external test program is an offline protocol fixture.
use super::*;
use crate::orchestration::{
    acp_peer::Pin,
    contract::{AuthenticatedPrincipal, CreateRunParams},
    listener_win::WindowsPipeListener,
    service::OrchestrationService,
    store::now_ms,
    supervisor::{OrchestrationSupervisor, SupervisorConfig},
    supervisor_actors::WorkerActor,
};
use std::net::{Ipv4Addr, TcpListener};
use taomni_profile_locks::windows_private_files::create_sqlite_directory;

#[tokio::test]
#[ignore = "Requires Windows LPAC, paired CLI, private profile and provisioned offline ACP fixture"]
async fn orchestration_native_windows_text_lpac_release_and_cleanup() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let peer = Pin::configured().unwrap();
    assert!(peer.text_only());
    assert_eq!(peer.name, "offline.qa");
    let root = tempfile::tempdir().unwrap();
    let profile = root.path().join("private-qa-profile-文字");
    create_sqlite_directory(&profile).unwrap();
    let owner = Arc::new(OrchestrationService::open_persistent(&profile, "text").unwrap());
    let listener = WindowsPipeListener::start(&owner).unwrap();
    let control = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    control.set_nonblocking(true).unwrap();
    let port = control.local_addr().unwrap().port();
    let agent = std::env::var("TAOMNI_ORCH_ACP_BIN").unwrap();
    let cli = crate::orchestration::cli_install::resolve_managed_cli_binary(
        &std::env::current_exe().unwrap(),
    )
    .unwrap()
    .path;
    let runtime = OrchestrationSupervisor::new(
        owner.clone(),
        SupervisorConfig {
            claude_binary: String::new(),
            cli_binary: None,
            worktree_base_dir: profile.join("worktrees"),
            default_repo_root: None,
            proxy_url: None,
        },
    )
    .with_provider_binaries(None, Some(agent.clone()));
    let now = now_ms();
    let main = AuthenticatedPrincipal::desktop_human("main", now);
    let task = owner
        .commit(|s| {
            let (run, id, _) = s.create_scoped_plan(
                "desktop-human",
                &CreateRunParams {
                    project_id: "private-qa-profile".into(),
                    base_ref: "main".into(),
                    objective: format!("loopback:{port}"),
                    lead_agent: "acp-v2".into(),
                    policy_ref: None,
                },
                &[],
                now,
            )?;
            let scope = ["worktree:read".to_string()];
            let (count, _) = s.approve_or_cancel_plan(
                &run,
                "desktop-human",
                "approve",
                Some("private-qa-profile"),
                Some("main"),
                Some(&scope),
                now,
            )?;
            assert_eq!(count, 1);
            crate::orchestration::acp_peer::text_plan::remember(
                s,
                &main,
                &run,
                Some(&scope),
                Some(&json!(peer.binding())),
                now,
            )?;
            Ok(id)
        })
        .unwrap();
    let dispatch = runtime.tick_claim_and_launch().await.unwrap().unwrap();
    assert_eq!(dispatch.task_id, task);
    let (mut events, actor, lease) = {
        let mut workers = runtime.workers.lock().await;
        let worker = workers.get_mut(&dispatch.dispatch_id).unwrap();
        assert!(worker.worktree.is_none());
        let WorkerActor::Acp(actor) = &worker.actor else {
            panic!("wrong adapter")
        };
        (
            worker.initial_rx.take().unwrap(),
            actor.clone(),
            worker.lease_file.as_deref().unwrap().to_owned(),
        )
    };
    let stage = PathBuf::from(actor.child.lock().await.cwd().unwrap());
    assert!(stage.is_dir() && !stage.starts_with(&profile) && lease.is_file());
    let mut accepted = false;
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            match events.recv().await.unwrap().event {
                AdapterEvent::PromptAccepted { .. } => accepted = true,
                AdapterEvent::ForegroundEnded { stop_reason } => {
                    assert_eq!(stop_reason, "end_turn");
                    break;
                }
                AdapterEvent::RequiresAction { .. } | AdapterEvent::Disconnected { .. } => {
                    panic!("unexpected ACP event")
                }
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    assert!(accepted && actor.pending_permissions().is_empty());
    assert_eq!(
        control.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    actor
        .verify_text(&owner, &dispatch, &lease, None, &agent)
        .unwrap();
    assert!(
        actor
            .verify_text(&owner, &dispatch, &lease, Some("replaced"), &agent)
            .is_err()
    );
    let proof = runtime
        .stop_and_settle(&dispatch.dispatch_id)
        .await
        .unwrap();
    assert_eq!(proof.exit_code, Some(0));
    assert!(proof.confirmed_exited && proof.pid.is_some());
    assert!(!lease.exists() && !stage.exists());
    assert_eq!(owner.store_guard().unwrap().active_slot_count().unwrap(), 0);
    let program = PathBuf::from(&agent);
    let make = || taomni_agent_isolation::text::Request {
        cli: &cli,
        cli_sha256: &peer.cli_sha256,
        worker: &program,
        worker_sha256: &peer.worker_sha256,
        version: env!("CARGO_PKG_VERSION"),
    };
    let mut wrong = make();
    let other = "a".repeat(64);
    wrong.worker_sha256 = &other;
    assert!(wrong.prepare(|| true).is_err());
    let mut wrong = make();
    wrong.cli_sha256 = &other;
    assert!(wrong.prepare(|| true).is_err());
    assert!(make().prepare(|| false).is_err());
    let suspended = make().prepare(|| true).unwrap();
    let (mut running, _streams) = suspended.start().unwrap();
    let path = running.root().to_owned();
    running.terminate();
    tokio::time::timeout(Duration::from_secs(8), async {
        while !matches!(running.try_wait(), Ok(Some(_))) {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    })
    .await
    .unwrap();
    assert!(!path.exists());
    listener.stop();
}
