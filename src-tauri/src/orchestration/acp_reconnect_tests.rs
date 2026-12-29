use super::*;
use crate::orchestration::{
    authority,
    contract::{AuthenticatedPrincipal, CreateRunParams, CreateTaskParams, PrincipalRole},
    lease_renewal,
    supervisor::SupervisorConfig,
};
use rusqlite::params;

fn pin() -> Pin {
    serde_json::from_value(json!({
        "name":"fixture","version":"2.0","activeResume":true,
        "workerSha256":"a".repeat(64),"cliSha256":"b".repeat(64)
    }))
    .unwrap()
}

fn seed(s: &mut OrchestrationStore, pin: Pin, now: i64) -> Result<Binding> {
    let (run, _) = s.create_run(
        "desktop-human",
        &CreateRunParams {
            project_id: "example".into(),
            lead_agent: "acp-v2".into(),
            base_ref: "main".into(),
            objective: "review".into(),
            policy_ref: None,
        },
        now,
    )?;
    s.create_task(&CreateTaskParams{
        run_id:run,title:"test".into(),agent_id:"acp-v2".into(),parent_task_id:None,
        depends_on:vec![],branch:None,requested_scope:vec!["worktree:read".into()],
        spec:json!({"planOnly":false,"approvedBy":"desktop-human","approvedAtMs":now,"acpPeerRef":pin.binding()})
    },now)?;
    let claim = s.claim_next(now)?.unwrap();
    s.mark_dispatch_active(&claim.dispatch_id, now)?;
    Ok(Binding {
        claim,
        prompt: 3,
        waiting: None,
        prior_activity: Vec::new(),
        closed_tree: None,
        session: "private-session".into(),
        pin,
    })
}

fn started(s: &OrchestrationStore, b: &Binding, now: i64) {
    let c = &b.claim;
    s.conn.execute("INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,
        context_generation,submission,foreground_state,liveness,updated_at)
        VALUES('sess-'||?1,?1,'acp',?2,'default',?3,'tree',?4,'accepted','running','live',?5)",
        params![c.dispatch_id,b.pin.version,b.session,c.epoch,now]).unwrap();
    s.record_acp_foreground(&c.dispatch_id, c.epoch, &b.session, now)
        .unwrap();
}

fn projection(s: &OrchestrationStore) -> Value {
    let main = s
        .build_snapshot_for_window("snapshot".into(), "main", true)
        .unwrap();
    assert!(!main.tasks.to_string().contains("private-session"));
    assert!(
        s.build_snapshot_for_window("other".into(), "detached", true)
            .unwrap()
            .tasks[0]["acpRecovery"]
            .is_null()
    );
    main.tasks[0]["acpRecovery"].clone()
}

#[test]
fn r259_dispatch_blocks_cli_and_retains_the_same_slot_and_budget_until_reattachment() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let b = seed(&mut s, pin(), 100).unwrap();
    started(&s, &b, 101);
    let c = &b.claim;
    let caller = AuthenticatedPrincipal {
        role: PrincipalRole::Worker,
        subject: format!("worker:{}", c.task_id),
        run_id: Some(c.run_id.clone()),
        dispatch_id: Some(c.dispatch_id.clone()),
        epoch: Some(c.epoch as u64),
        channel: "local-ipc".into(),
        audience: "cli".into(),
        device_id: None,
        authenticated_at_ms: 102,
    };
    let counts = || {
        s.conn.query_row(
        "SELECT d.slot_held,d.epoch,(SELECT count(*) FROM budget_reservations WHERE dispatch_id=d.id),
            (SELECT count(*) FROM grants WHERE dispatch_id=d.id) FROM dispatches d WHERE d.id=?1",
        [&c.dispatch_id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,i64>(3)?))).unwrap()
    };
    let initial = counts();
    assert_eq!((initial.0, initial.1, initial.3), (1, 1, 1));
    assert!(authority::resolve_bound_caller(&s, &caller).is_ok());
    let reviewed = b.revision(&s, false, 102).unwrap();
    b.transition(&s, true, 103).unwrap();
    assert_eq!(counts(), initial);
    assert_eq!(projection(&s), "reconnecting");
    assert!(authority::resolve_bound_caller(&s, &caller).is_err());
    assert!(b.revision(&s, false, 104).is_err());
    assert_eq!(b.revision(&s, true, 104).unwrap(), reviewed);
    b.transition(&s, false, 105).unwrap();
    b.mark_failed(&s).unwrap();
    assert_eq!(projection(&s), "reconnected");
    assert_eq!(counts(), initial);
    assert!(b.revision(&s, false, 106).is_err());
    assert!(b.revision(&s, true, 106).is_err());
    assert!(authority::resolve_bound_caller(&s, &caller).is_ok());
}

#[test]
fn r259_recovery_refuses_changed_owner_task_scope_session_peer_and_prior_interrupt() {
    for mutation in [
        "UPDATE sessions SET native_session_ref='other'",
        "UPDATE sessions SET version='changed'",
        "DELETE FROM sessions",
        "UPDATE tasks SET requested_scope_json='[\"worktree:read\",\"worktree:write\"]'",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.approvedBy','other')",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.acpPeerRef','changed')",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.modelId','other')",
        "UPDATE tasks SET state='waiting_input'",
        "UPDATE runs SET coordinator_principal='other'",
        "UPDATE grants SET actions_json='[\"worktree:write\"]'",
    ] {
        let mut s = OrchestrationStore::open_in_memory("g").unwrap();
        let b = seed(&mut s, pin(), 100).unwrap();
        started(&s, &b, 101);
        b.revision(&s, false, 101).unwrap();
        b.transition(&s, true, 102).unwrap();
        s.conn.execute(mutation, []).unwrap();
        assert!(b.revision(&s, true, 103).is_err(), "{mutation}");
        b.mark_failed(&s).unwrap();
        b.mark_failed(&s).unwrap();
        assert_eq!(projection(&s), "unverified");
        assert_eq!(
            s.conn
                .query_row(
                    "SELECT count(*) FROM events WHERE event_type='dispatch.acp_reconnect_failed'",
                    [],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            1
        );
        let principal = AuthenticatedPrincipal {
            role: PrincipalRole::Worker,
            subject: format!("worker:{}", b.claim.task_id),
            dispatch_id: Some(b.claim.dispatch_id.clone()),
            run_id: Some(b.claim.run_id.clone()),
            epoch: Some(1),
            audience: "cli".into(),
            channel: "local-ipc".into(),
            device_id: None,
            authenticated_at_ms: 100,
        };
        assert!(authority::resolve_bound_caller(&s, &principal).is_err());
    }
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let b = seed(&mut s, pin(), 100).unwrap();
    started(&s, &b, 101);
    s.append_event(
        Some(&b.claim.run_id),
        &b.claim.dispatch_id,
        1,
        "dispatch.acp_interrupt",
        &json!({"status":"requested"}),
        102,
    )
    .unwrap();
    assert!(b.revision(&s, false, 103).is_err());
}

async fn publish(runtime: &OrchestrationSupervisor, b: &Binding) -> PublishedLease {
    let host = &runtime.service;
    let c = &b.claim;
    let proxy = host
        .leases
        .issue(
            format!("worker:{}", c.task_id),
            PrincipalRole::Worker,
            host.generation(),
            host.instance_id(),
            Some(c.run_id.clone()),
            Some(c.dispatch_id.clone()),
            c.epoch as u64,
            "cli",
            now_ms(),
        )
        .unwrap();
    launch_admission::scope(
        host.clone(),
        host.vault_epoch(),
        billing_admission::launch(None, async {
            lease_renewal::publish(runtime, c, &proxy, "acp-v2", r#"["worktree:read"]"#).unwrap()
        }),
    )
    .await
}

#[tokio::test]
async fn r259_same_original_lease_must_be_current_and_a_vault_transition_ends_the_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let host = Arc::new(OrchestrationService::open_persistent(dir.path(), "g").unwrap());
    let runtime = OrchestrationSupervisor::new(
        host.clone(),
        SupervisorConfig {
            claude_binary: String::new(),
            cli_binary: None,
            worktree_base_dir: dir.path().into(),
            default_repo_root: None,
            proxy_url: None,
        },
    );
    let b = host.commit(|s| seed(s, pin(), now_ms())).unwrap();
    let file = publish(&runtime, &b).await;
    let epoch = host.vault_epoch();
    let check = || verify_lease(&host, &host.store_guard().unwrap(), &b, &file, epoch);
    check().unwrap();
    assert!(verify_lease(&host, &host.store_guard().unwrap(), &b, &file, epoch + 1).is_err());
    host.on_vault_locked(now_ms()).unwrap();
    assert!(check().is_err());
}

#[test]
fn r259_replacement_turn_never_accepts_an_event_from_the_lost_physical_transport() {
    let mut cursor = ActorEventCursor::new(1, 1, Some("root".into()));
    let mut e = AdapterEventEnvelope {
        attempt_epoch: 1,
        context_generation: 1,
        source_seq: 3,
        session_ref: "root".into(),
        turn_ref: Some("acp-3".into()),
        event: AdapterEvent::ForegroundRunning,
    };
    assert!(cursor.accepts(&e));
    e.event = AdapterEvent::Disconnected {
        reason: "acp_transport_closed".into(),
    };
    e.source_seq = 5;
    assert!(!cursor.reconnecting(&e));
    e.source_seq = 4;
    assert!(cursor.reconnecting(&e));
    let mut replacement = ActorEventCursor::new(1, 2, Some("root".into()));
    assert!(!replacement.accepts(&e));
    e.event = AdapterEvent::ForegroundRunning;
    e.context_generation = 2;
    e.source_seq = 2;
    assert!(replacement.accepts(&e));
    assert!(!cursor.accepts(&e));
}

#[path = "acp_resident_reconnect_tests.rs"]
mod resident;

#[path = "acp_background_record_tests.rs"]
mod background;

#[path = "acp_history_record_tests.rs"]
mod history_tests;

#[path = "acp_tree_record_tests.rs"]
mod tree_tests;
