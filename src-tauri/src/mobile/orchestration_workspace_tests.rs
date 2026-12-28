//! Admission and recovery without spawning Git.
use super::*;

#[tokio::test]
async fn r48_queued_workspace_request_cannot_inherit_operate_regrant() {
    use crate::mobile::orchestration_routes::workspace::{
        capture_workspace, workspace_op_blocking,
    };
    let f = Fixture::new();
    let target = f.root.join("queued");
    let body: WorkspaceOpBody = serde_json::from_value(json!({
        "action":"create","targetDir":target,"expectedGeneration":f.generation
    }))
    .unwrap();
    let admission = capture_workspace(&f.service, &f.headers, &body)
        .map_err(|e| e.0)
        .unwrap();
    for operate in [false, true] {
        f.service
            .runtime
            .auth
            .lock()
            .unwrap()
            .set_capabilities(
                &f.device,
                DeviceCapabilities {
                    observe: true,
                    operate,
                    reply: false,
                    approve: false,
                },
            )
            .unwrap();
    }
    let result = workspace_op_blocking(f.service.clone(), f.headers.clone(), body, admission);
    assert_eq!(result.err().unwrap().0, "workspace_authority_changed");
    assert!(!target.exists());
}

#[tokio::test]
async fn r48_database_scope_leaves_plugin_admission_available_to_writer() {
    use crate::mobile::orchestration_workspace::WorkspaceMutation;
    let f = Fixture::new();
    let state = f.service.core.state();
    state
        .plugins
        .initialize_vault(&state.core.vault, "Workspace-test-only-2026!")
        .unwrap();
    let epoch = f
        .service
        .runtime
        .auth
        .lock()
        .unwrap()
        .handover_epoch(&f.device)
        .unwrap();
    let core = state.core.orchestration.service();
    let gate = WorkspaceMutation::begin(
        &f.service,
        f.device.clone(),
        epoch,
        core.vault_epoch(),
        &f.generation,
        f.root.join("target"),
    )
    .map_err(|e| e.0)
    .unwrap();
    let permit = state
        .plugins
        .admit_core_operation(
            taomni_plugin_services::OperationKind::ReadData,
            Instant::now() + Duration::from_secs(10),
        )
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let available = gate
            .with_authorized_device(|_| {
                scope.spawn(move || {
                    let ok = core.commit(|_| Ok(permit.check_current().is_ok())).unwrap();
                    let _ = tx.send(ok);
                });
                Ok(rx.recv_timeout(Duration::from_secs(3)))
            })
            .map_err(|e| e.0)
            .unwrap();
        assert_eq!(available, Ok(true));
    });
}

#[tokio::test]
async fn r48_interrupted_prepared_intents_have_no_publication_and_can_retire() {
    let f = Fixture::new();
    let target = f.root.join("prepared");
    let epoch = f
        .service
        .runtime
        .auth
        .lock()
        .unwrap()
        .handover_epoch(&f.device)
        .unwrap();
    let binding = Binding::new(&f.service, f.device.clone(), epoch, target.clone())
        .map_err(|e| e.0)
        .unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    for (command, owner, receipt, action) in [
        (
            COMMAND,
            binding.owner.clone(),
            json!({"nonce":"test-clone","status":"prepared","hostProxyUsed":false,"cleanupPending":false}),
            "clone_status",
        ),
        (
            "mobile.workspace.commit",
            format!("mobile-commit:{}:{epoch}", f.device),
            json!({"nonce":"test-commit","status":"running","preparing":true}),
            "commit_status",
        ),
    ] {
        f.service.core.state().core.orchestration.service().commit(|s|{
            s.conn.execute("INSERT INTO idempotency_keys(generation,principal_id,command,request_id,args_hash,
                state,entity_ref,receipt_json,expires_at,created_at)
                VALUES(?1,?2,?3,?4,'fixture','in_flight',?5,?6,?7,?8)",
                params![binding.generation,owner,command,id,binding.target_hash,receipt.to_string(),i64::MAX,now_ms()]).unwrap();
            Ok(())
        }).unwrap();
        for _ in 0..2 {
            let status = f.route(action, &target, &id, None).await.unwrap();
            assert_eq!(status["status"], "cancelled");
        }
    }
    assert!(!target.exists());
}
