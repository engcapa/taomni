//! Local-only changes to temporary library rows and authorization receipts.
use super::*;

#[tokio::test]
async fn r766_public_name_rejects_sqlite_aba_writer_conflicts_schema_changes_and_source_substitution()
 {
    let local = Local::new(PUBLIC_PROFILE);
    let id = local.save("Atlas local");
    let view = local.preview(&id).unwrap();
    local
        .core
        .execute_batch(
            "UPDATE sessions SET host='http://127.0.0.1:6500/';
         UPDATE sessions SET host='http://127.0.0.1:5173/';",
        )
        .unwrap();
    assert!(
        local
            .call(json!({"type":"check","review":view["review"]}))
            .is_err()
    );
    assert!(local.call(Local::start(&view)).is_err());
    let fresh = local.preview(&id).unwrap();
    local.core.execute_batch("BEGIN IMMEDIATE;").unwrap();
    assert!(local.call(Local::start(&fresh)).is_err());
    local.core.execute_batch("ROLLBACK;").unwrap();
    assert!(local.call(Local::start(&fresh)).is_err());
    assert_eq!(local.history(), json!([]));
    let (view, op) = local.ready(&id).await;
    local
        .core
        .execute_batch(
            "UPDATE sessions SET name='temporary';
        UPDATE sessions SET name='Dev · Atlas local';",
        )
        .unwrap();
    assert!(!local.get(&op).ok);
    assert!(local.call(Local::start(&view)).is_err());
    let second = Local::new(PUBLIC_PROFILE);
    let id = second.save("Atlas local");
    second
        .core
        .execute_batch("CREATE TRIGGER bad_source AFTER INSERT ON sessions BEGIN SELECT 1; END;")
        .unwrap();
    assert!(second.call(json!({"type":"list"})).is_err());
    assert!(second.preview(&id).is_err());
    let third = Local::new(PUBLIC_PROFILE);
    let id = third.save("Atlas local");
    let (_, op) = third.ready(&id).await;
    let original = third.f.temp.path().join("taomni.db");
    let held = third.f.temp.path().join("previous.db");
    std::fs::rename(&original, &held).unwrap();
    std::fs::copy(&held, &original).unwrap();
    assert!(!third.get(&op).ok);
    assert!(third.call(json!({"type":"list"})).is_err());
}

#[tokio::test]
async fn r766_public_name_rejects_foreign_dispatch_revoked_grant_and_replaced_lease() {
    let local = Local::new(PUBLIC_PROFILE);
    let id = local.save("Atlas local");
    let (_, op) = local.ready(&id).await;
    let other = Local::new(PUBLIC_PROFILE);
    assert!(!other.get(&op).ok);
    assert!(!other.status(&op).ok);
    assert!(other.preview(&id).is_err());
    let foreign = other.owner(other.body(json!({"type":"cancel","operationId":op})));
    assert!(foreign.is_err());
    let stale = local.replace_lease();
    assert!(!local.get(&op).ok);
    let message = handle_ipc_envelope(
        &local.f.owner,
        &local.f.owner.leases,
        &json!({
            "handshake":{"protocol":ORCHESTRATION_PROTOCOL_V1,"generation":"g","instanceId":local.f.owner.instance_id(),
            "leaseToken":stale.token,"capabilities":["cli",cli_pairing()]},
            "request":{"requestId":"b".repeat(64),"command":"domain.execute","protocol":ORCHESTRATION_PROTOCOL_V1,
                "params":{"action":"session.get","operationId":op,"view":"publicDevelopment"}}
        }),
        "cli",
    );
    assert!(!message.ok);
    assert_ne!(local.history()[0]["state"], "consumed");
    let id = other.save("Atlas local");
    let (_, op) = other.ready(&id).await;
    other
        .f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .execute(
            "UPDATE grants SET revoked_at=?1 WHERE dispatch_id=?2",
            params![now_ms(), other.f.dispatch()],
        )
        .unwrap();
    assert!(!other.get(&op).ok);
    assert!(other.call(json!({"type":"list"})).is_err());
}

#[tokio::test]
async fn r766_public_profile_review_lost_or_withdrawn_source_and_session_audit_never_release_a_name()
 {
    for (sql, personal) in [
        ("DELETE FROM audit_log WHERE operation_id=?1", true),
        (
            "UPDATE audit_log SET result='{}' WHERE operation_id=?1",
            true,
        ),
        (
            "DELETE FROM settings WHERE key='browser.profile.v1.'||?1",
            true,
        ),
        (
            "UPDATE audit_log SET actor='other' WHERE operation_id=?1",
            false,
        ),
        (
            "UPDATE audit_log SET decision='refused' WHERE operation_id=?1",
            false,
        ),
        (
            "UPDATE audit_log SET policy='worker.browser.document.v1' WHERE operation_id=?1",
            false,
        ),
    ] {
        let local = Local::new(PUBLIC_PROFILE);
        let id = local.save("Atlas local");
        let (_, op) = local.ready(&id).await;
        let live = local
            .f
            .owner
            .worker_sessions
            .find(local.f.dispatch())
            .unwrap()
            .unwrap();
        assert!(local.f.owner.store_guard().unwrap().conn.execute(
            "UPDATE worker_session_receipts SET target_digest=lower(hex(randomblob(32))) WHERE operation_id=?1",[&op]
        ).is_err());
        assert_eq!(
            local
                .f
                .owner
                .store_guard()
                .unwrap()
                .conn
                .execute(sql, [if personal { &id } else { &op }])
                .unwrap(),
            1
        );
        assert!(live.ensure_current().is_err());
        assert!(!local.get(&op).ok);
        assert!(!local.status(&op).ok);
    }
}

#[tokio::test]
async fn r766_public_name_separate_owner_revocation_and_lost_receipt_recovery_cannot_replay_or_restore()
 {
    let local = Local::new(PUBLIC_PROFILE);
    let id = local.save("Atlas local");
    let (_, op) = local.ready(&id).await;
    let cmd = json!({"type":"cancel","operationId":op});
    assert!(
        local
            .f
            .request(cmd.clone())
            .apply_for(&local.f.owner, local.f.owner.vault_epoch(), WEB)
            .is_err()
    );
    assert!(
        local
            .call(json!({"type":"cancel","operationId":fresh()}))
            .is_err()
    );
    assert_eq!(local.call(cmd).unwrap()["status"], "revoked");
    assert_eq!(local.history()[0]["state"], "revoked");
    assert!(!local.get(&op).ok);
    let local = Local::new(PUBLIC_PROFILE);
    let id = local.save("Atlas local");
    let (view, op) = local.ready(&id).await;
    let new = local.f.owner.subscribe("main").unwrap().subscription_id;
    let body = local.body(json!({"type":"history"}));
    let recovered = local
        .profile(json!({"generation":"g","subscriptionId":new,"profile":body}))
        .unwrap();
    assert_eq!(recovered["items"][0]["operationId"], op);
    local.private(&recovered, false);
    assert!(local.call(Local::start(&view)).is_err());
    let backup = local.f.temp.path().join("backup.db");
    let store = local.f.owner.store_guard().unwrap();
    store.backup_to_path(&backup).unwrap();
    let bytes = std::fs::read(&backup).unwrap();
    for text in [
        "Atlas local",
        "127.0.0.1:5173",
        view["review"].as_str().unwrap(),
    ] {
        assert!(!bytes.windows(text.len()).any(|v| v == text.as_bytes()));
    }
    let copied = Connection::open(backup).unwrap();
    assert_eq!(copied.query_row(
        "SELECT COUNT(*) FROM settings WHERE key GLOB 'worker.session.*' OR key GLOB 'browser.profile.v1.*'",
        [],|r|r.get::<_,i64>(0)).unwrap(),0);
    recover(&store.conn, now_ms()).unwrap();
    for conn in [&store.conn, &copied] {
        assert_eq!(conn.query_row(
            "SELECT r.state,a.result FROM worker_session_receipts r JOIN audit_log a USING(operation_id) WHERE operation_id=?1",
            [&op],|r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))
        ).unwrap(),("revoked".to_owned(),"revoked".to_owned()));
    }
    drop(store);
    assert!(!local.get(&op).ok);
}

#[tokio::test]
async fn r766_public_name_owner_and_vault_transitions_reject_old_consent_and_clear_live_delivery() {
    let local = Local::new(PUBLIC_PROFILE);
    let id = local.save("Atlas local");
    let view = local.preview(&id).unwrap();
    assert!(local.f.owner.unsubscribe(&local.subscription));
    assert!(local.call(Local::start(&view)).is_err());
    let new = local.f.owner.subscribe("main").unwrap().subscription_id;
    let body = local.body(Local::start(&view));
    assert!(
        local
            .profile(json!({"generation":"g","subscriptionId":new,"profile":body}))
            .is_err()
    );
    let local = Local::new(PUBLIC_PROFILE);
    let id = local.save("Atlas local");
    let (_, op) = local.ready(&id).await;
    let live = local
        .f
        .owner
        .worker_sessions
        .find(local.f.dispatch())
        .unwrap()
        .unwrap();
    local.f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(local.call(json!({"type":"list"})).is_err());
    assert!(local.call(json!({"type":"history"})).is_err());
    assert!(!local.get(&op).ok);
    assert!(live.stop.is_cancelled());
    assert!(live.data.lock().unwrap().is_none());
}
