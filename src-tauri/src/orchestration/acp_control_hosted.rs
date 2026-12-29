//! The only path here which starts a process. Serial hosted runner only.
use super::*;
use crate::orchestration::{
    acp_actor::AcpLaunchPlan,
    actor_event_cursor::ActorEventCursor,
    adapters::AdapterEvent,
    contract::{CreateRunParams, CreateTaskParams, PrincipalRole},
    provider_guard::ManagedLaunchFixture,
    supervisor::{ActiveWorker, SupervisorConfig},
    supervisor_lease::PublishedLease,
};

const AGENT: &str = "acp-v2";

#[tokio::test]
#[ignore = "Requires managed Linux namespaces, isolated UDS, matching CLI and disposable ACP peer"]
async fn orchestration_native_acp_individual_controls_preserve_siblings_and_slot() {
    control_scenario(false).await;
}

#[tokio::test]
#[ignore = "Requires managed Linux namespaces, isolated UDS, matching CLI and disposable ACP peer"]
async fn orchestration_native_acp_verified_foreground_interruption_requires_exit() {
    control_scenario(true).await;
}

async fn control_scenario(foreground: bool) {
    let fixture = ManagedLaunchFixture::new();
    let cli = PathBuf::from(std::env::var_os("TAOMNI_QA_CLI").unwrap())
        .canonicalize()
        .unwrap();
    let service = Arc::new(OrchestrationService::open_persistent(&fixture.profile, "g").unwrap());
    let runtime = OrchestrationSupervisor::new(
        service.clone(),
        SupervisorConfig {
            claude_binary: String::new(),
            cli_binary: Some(cli.clone()),
            worktree_base_dir: fixture.profile.clone(),
            default_repo_root: None,
            proxy_url: None,
        },
    );
    let now = now_ms();
    let claim = service
        .commit(|s| {
            let (run, _) = s.create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: "sandbox".into(),
                    lead_agent: AGENT.into(),
                    base_ref: "main".into(),
                    objective: "observe".into(),
                    policy_ref: None,
                },
                now,
            )?;
            s.create_task(
                &CreateTaskParams {
                    run_id: run,
                    title: "test".into(),
                    agent_id: AGENT.into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    spec: json!({}),
                    requested_scope: vec!["worktree:read".into()],
                    branch: None,
                },
                now,
            )?;
            let c = s.claim_next(now)?.unwrap();
            s.mark_dispatch_active(&c.dispatch_id, now)?;
            Ok(c)
        })
        .unwrap();
    let lease = service
        .leases
        .issue(
            format!("worker:{}", claim.task_id),
            PrincipalRole::Worker,
            "g",
            service.instance_id(),
            Some(claim.run_id.clone()),
            Some(claim.dispatch_id.clone()),
            claim.epoch as u64,
            "cli",
            now,
        )
        .unwrap();
    let published =
        PublishedLease::publish(&fixture.profile, &claim.dispatch_id, &lease.token).unwrap();
    let env = vec![
        ("TAOMNI_MANAGED_PROVIDER".into(), "1".into()),
        ("TAOMNI_WORKTREE_READ_ONLY".into(), "1".into()),
        ("TAOMNI_PROVIDER_INSTANCE".into(), "acp".into()),
        (
            "TAOMNI_PROFILE_DIR".into(),
            fixture.profile.display().to_string(),
        ),
        ("TAOMNI_LEASE_FILE".into(), published.display().to_string()),
        ("TAOMNI_DISPATCH_ID".into(), claim.dispatch_id.clone()),
        ("TAOMNI_RUN_ID".into(), claim.run_id.clone()),
        ("TAOMNI_TASK_ID".into(), claim.task_id.clone()),
        ("TAOMNI_AGENT_ID".into(), AGENT.into()),
        ("TAOMNI_CLI_BIN".into(), cli.display().to_string()),
    ];
    let actor = Arc::new(
        AcpActor::spawn(AcpLaunchPlan {
            binary: std::env::var("TAOMNI_ORCH_ACP_BIN").unwrap(),
            args: vec!["--acp".into()],
            worktree_cwd: fixture.cwd.clone(),
            requested_version: AcpProtocolVersion::V2,
            attempt_epoch: claim.epoch as u64,
            context_generation: claim.epoch as u64,
            proxy_url: None,
            extra_env: env,
        })
        .await
        .unwrap(),
    );
    let mut events = actor.subscribe();
    let worker = WorkerActor::Acp(actor.clone());
    runtime.workers.lock().await.insert(
        claim.dispatch_id.clone(),
        ActiveWorker {
            claim: claim.clone(),
            agent_id: AGENT.into(),
            actor: worker.clone(),
            pending_resume: None,
            event_cursor: ActorEventCursor::new(claim.epoch as u64, claim.epoch as u64, None),
            initial_rx: None,
            worktree: None,
            lease_file: Some(published),
            approval_keys: Default::default(),
            pump_spawned: true,
        },
    );
    let call = |window: &'static str, answer: Value| {
        execute_live(&service,&runtime,window,serde_json::from_value(
        json!({"generation":"g","taskId":claim.task_id,"dispatchId":claim.dispatch_id,"answer":answer,"foreground":foreground})
    ).unwrap())
    };
    timeout(Duration::from_secs(30),async {
        assert_eq!(actor.ensure_session(None,&fixture.cwd.to_string_lossy()).await.unwrap().0,"root");
        if foreground {
            assert_eq!(actor.prompt("interrupt").await.unwrap(),"one");
            loop {
                let env=events.recv().await.unwrap();
                let running=matches!(&env.event,AdapterEvent::ForegroundRunning);
                runtime.handle_actor_event(&claim.dispatch_id,AGENT,&worker,env,"main").await.unwrap();
                if running { break; }
            }
            assert!(call("detached",Value::Null).await.is_err());
            let preview=call("main",Value::Null).await.unwrap();
            assert_eq!(preview["status"],"running");
            assert!(!preview.to_string().contains("root"));
            let decision=json!({"ordinal":1,"confirmed":true,"review":preview["review"]});
            let sent=call("main",decision.clone()).await.unwrap();
            assert_eq!(sent["status"],"sent");
            assert_eq!(sent["kind"],"foreground");
            assert!(call("main",decision).await.is_err());
            assert_eq!(service.store_guard().unwrap().active_slot_count().unwrap(),1);
            let env=events.recv().await.unwrap();
            assert!(matches!(&env.event,AdapterEvent::ForegroundEnded{stop_reason} if stop_reason=="cancelled"));
            let (finished,proof)=runtime.handle_actor_event(&claim.dispatch_id,AGENT,&worker,env,"main").await.unwrap();
            assert!(finished && proof.is_some_and(|p|p.confirmed_exited && p.exit_code==Some(0)));
            let s=service.store_guard().unwrap();
            assert_eq!(s.active_slot_count().unwrap(),0);
            let snap=s.build_snapshot_for_window("initial".into(),"main",true).unwrap();
            assert_eq!(snap.tasks[0]["state"],"cancelled");
            assert_eq!(snap.tasks[0]["acpInterruption"],"stopped");
            let count:i64=s.conn.query_row("SELECT COUNT(*) FROM events WHERE event_type='dispatch.acp_interrupt'",[],|r|r.get(0)).unwrap();
            assert_eq!(count,2);
            return;
        }
        assert_eq!(actor.prompt("check").await.unwrap(),"one");
        loop {
            let env=events.recv().await.unwrap();
            let waiting=matches!(&env.event,AdapterEvent::AcpBackground{activity:Some(_)});
            runtime.handle_actor_event(&claim.dispatch_id,AGENT,&worker,env,"main").await.unwrap();
            if waiting{break}
        }
        assert!(call("detached",Value::Null).await.is_err());
        for (index,status) in [(3,"accepted"),(1,"accepted"),(2,"sent")]{
            let view=call("main",Value::Null).await.unwrap();
            assert!(!view.to_string().contains("private-"));
            assert_eq!(view["items"].as_array().unwrap().len(),3);
            let decision=json!({"ordinal":index,"review":view["review"],"confirmed":true});
            assert_eq!(call("main",decision.clone()).await.unwrap()["status"],status);
            assert!(call("main",decision).await.is_err());
            assert_eq!(service.store_guard().unwrap().active_slot_count().unwrap(),1);
        }
        let mut cleared=false;
        loop {
            match events.recv().await.unwrap().event {
                AdapterEvent::AcpBackground{activity:None}=>cleared=true,
                AdapterEvent::ForegroundEnded{stop_reason}=>{assert_eq!(stop_reason,"end_turn");assert!(cleared);break;}
                event=>panic!("unexpected event {event:?}"),
            }
        }
        assert!(call("main",Value::Null).await.is_err());
        let proof=actor.stop().await;
        assert!(proof.confirmed_exited);
        assert_eq!(proof.exit_code,Some(0));
        let history:String=service.store_guard().unwrap().conn.query_row(
            "SELECT group_concat(projection_json) FROM events WHERE event_type='dispatch.acp_cancel'",[],|r|r.get(0)
        ).unwrap();
        assert!(!history.contains("private-"));
        assert_eq!(history.matches("requested").count(),3);
    }).await.unwrap();
}
