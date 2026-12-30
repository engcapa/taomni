//! No member is ever returned before the last source and recipient have
//! also been rechecked, including ordinary editor commits between phases.
use super::*;

#[tokio::test]
async fn r896_group_unavailable_missing_used_and_ambiguous_profiles_are_not_selectable() {
    let local = Local::new(PUBLIC_PROFILES);
    let keep = local.save("Atlas local");
    let gone = local.save("Gone");
    let used = local.save("Used");
    let ambiguous = local.save("Beacon");
    let changed = local.save("Edited");
    local
        .core
        .execute_batch(
            "DELETE FROM sessions WHERE name='Dev · Gone';
        UPDATE sessions SET last_connected_at=123 WHERE name='Dev · Used';
        UPDATE sessions SET name='secret-title' WHERE name='Dev · Edited';
        INSERT INTO sessions(id,name,session_type,host,created_at,updated_at)
        VALUES('foreign','dev · BEACON','Browser','http://127.0.0.1:7000/',1,1);",
        )
        .unwrap();
    let listing = names(&local, json!({"type":"list"})).unwrap();
    let rows = listing["items"].as_array().unwrap();
    assert_eq!(rows.len(), 5);
    local.private(&listing, true);
    assert!(!listing.to_string().to_ascii_lowercase().contains("beacon"));
    for (id, status) in [
        (gone, "missing"),
        (used, "unavailable"),
        (ambiguous, "unavailable"),
        (changed, "unavailable"),
    ] {
        let item = rows.iter().find(|r| r["operationId"] == id).unwrap();
        assert_eq!(item["status"], status);
        assert!(item.get("name").is_none());
        assert!(preview(&local, &[keep.clone(), id]).is_err());
    }
    assert!(names(&local, json!({"type":"list","after":fresh()})).is_err());
}

#[tokio::test]
async fn r896_group_refuses_a_name_disclosing_another_selected_endpoint() {
    let local = Local::new(PUBLIC_PROFILES);
    let id = local.save("Atlas local");
    let draft = local
        .owner(json!({"type":"session.create","label":"Desk 5173","port":5210}))
        .unwrap();
    let saved = local
        .owner(
            json!({"type":"confirm","review":draft["review"],"operationId":draft["operationId"],
        "action":"session.create","confirmed":true,"developmentOnly":true}),
        )
        .unwrap();
    let cross = saved["profile"]["operationId"].as_str().unwrap().to_owned();
    let visible = names(&local, json!({"type":"list"})).unwrap();
    assert!(
        visible["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["status"] == "matches")
    );
    assert!(preview(&local, &[id.clone(), cross.clone()]).is_err());
    assert!(preview(&local, &[cross, id]).is_err());
    assert_eq!(history(&local), json!([]));
}

#[tokio::test]
async fn r896_group_aba_writer_busy_and_a_single_late_ordinary_edit_block_the_entire_release() {
    let local = Local::new(PUBLIC_PROFILES);
    let ids = pair(&local);
    let view = preview(&local, &ids).unwrap();
    let aba = "UPDATE sessions SET name='secret-title' WHERE name='Dev · Beacon lab';
        UPDATE sessions SET name='Dev · Beacon lab' WHERE name='secret-title';";
    local.core.execute_batch(aba).unwrap();
    assert!(names(&local, json!({"type":"check","review":view["review"]})).is_err());
    assert!(names(&local, authorize(&view)).is_err());
    let fresh = preview(&local, &ids).unwrap();
    local.core.execute_batch("BEGIN IMMEDIATE;").unwrap();
    assert!(names(&local, authorize(&fresh)).is_err());
    local.core.execute_batch("ROLLBACK;").unwrap();
    assert!(names(&local, authorize(&fresh)).is_err());
    assert_eq!(history(&local), json!([]));
    let (_, op) = ready(&local, &ids).await;
    local.core.execute_batch(aba).unwrap();
    assert!(!collect(&local, &op).ok);
    assert!(!local.status(&op).ok);
    assert_ne!(history(&local)[0]["state"], "consumed");
    let other = Local::new(PUBLIC_PROFILES);
    let (_, op) = ready(&other, &pair(&other)).await;
    other
        .core
        .execute(
            "UPDATE sessions SET last_connected_at=2 WHERE name='Dev · Beacon lab'",
            [],
        )
        .unwrap();
    assert!(!collect(&other, &op).ok);
    private(&other, &history(&other));
}

#[tokio::test]
async fn r896_group_exact_second_authorization_and_group_receipt_must_survive_until_delivery() {
    for (query, original) in [
        ("DELETE FROM audit_log WHERE operation_id=?1", true),
        (
            "UPDATE audit_log SET actor='someone-else' WHERE operation_id=?1",
            true,
        ),
        (
            "DELETE FROM settings WHERE key='browser.profile.v1.'||?1",
            true,
        ),
        (
            "UPDATE audit_log SET policy='worker.session.public-profile.v1' WHERE operation_id=?1",
            false,
        ),
        (
            "UPDATE audit_log SET decision='refused' WHERE operation_id=?1",
            false,
        ),
        (
            "UPDATE audit_log SET actor='someone-else' WHERE operation_id=?1",
            false,
        ),
    ] {
        let local = Local::new(PUBLIC_PROFILES);
        let ids = pair(&local);
        let (_, op) = ready(&local, &ids).await;
        assert_eq!(
            local
                .f
                .owner
                .store_guard()
                .unwrap()
                .conn
                .execute(query, [if original { &ids[1] } else { &op }])
                .unwrap(),
            1
        );
        assert!(!collect(&local, &op).ok);
        assert!(!local.status(&op).ok);
    }
}

#[tokio::test]
async fn r896_group_rejects_other_worker_grant_withdrawal_and_replaced_lease_even_after_ready() {
    let local = Local::new(PUBLIC_PROFILES);
    let (_, op) = ready(&local, &pair(&local)).await;
    let other = Local::new(PUBLIC_PROFILES);
    assert!(!collect(&other, &op).ok);
    assert!(names(&other, json!({"type":"cancel","operationId":op})).is_err());
    let stale = local.replace_lease();
    let message = handle_ipc_envelope(
        &local.f.owner,
        &local.f.owner.leases,
        &json!({
        "handshake":{"protocol":ORCHESTRATION_PROTOCOL_V1,"generation":"g","instanceId":local.f.owner.instance_id(),
            "leaseToken":stale.token,"capabilities":["cli",cli_pairing()]},
        "request":{"requestId":"a".repeat(64),"command":"domain.execute","protocol":ORCHESTRATION_PROTOCOL_V1,
            "params":{"action":"session.get","operationId":op,"view":"publicDevelopmentNames"}}
        }),
        "cli",
    );
    assert!(!message.ok);
    assert!(!collect(&local, &op).ok);
    let (_, op) = ready(&other, &pair(&other)).await;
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
    assert!(!collect(&other, &op).ok);
    assert!(names(&other, json!({"type":"list"})).is_err());
}

#[tokio::test]
async fn r896_group_vault_transition_clears_live_projection_and_refuses_stale_preview() {
    let local = Local::new(PUBLIC_PROFILES);
    let ids = pair(&local);
    let (view, op) = ready(&local, &ids).await;
    let live = local
        .f
        .owner
        .worker_sessions
        .find(local.f.dispatch())
        .unwrap()
        .unwrap();
    local.f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(live.stop.is_cancelled());
    assert!(live.data.lock().unwrap().is_none());
    assert!(!collect(&local, &op).ok);
    assert!(preview(&local, &ids).is_err());
    assert!(names(&local, authorize(&view)).is_err());
    assert!(names(&local, json!({"type":"history"})).is_err());
}

#[tokio::test]
async fn r896_group_owner_can_withdraw_after_receiver_change_without_reauthorizing_edited_content()
{
    let local = Local::new(PUBLIC_PROFILES);
    let (view, op) = ready(&local, &pair(&local)).await;
    let cancel = json!({"type":"cancel","operationId":op});
    let mut wrong = body(&local, cancel.clone());
    wrong["request"]["dispatchId"] = json!(fresh());
    assert!(local.owner(wrong).is_err());
    assert!(local.call(cancel.clone()).is_err());
    let replacement = local.f.owner.subscribe("main").unwrap().subscription_id;
    let reopen = |cmd| {
        local.profile(
            json!({"generation":"g","subscriptionId":replacement,"profile":body(&local,cmd)}),
        )
    };
    let list = reopen(json!({"type":"history"})).unwrap();
    private(&local, &list);
    assert_eq!(list["items"][0]["operationId"], op);
    local
        .core
        .execute(
            "UPDATE sessions SET name='secret-title' WHERE name='Dev · Beacon lab'",
            [],
        )
        .unwrap();
    assert_eq!(reopen(cancel).unwrap()["status"], "revoked");
    assert_eq!(
        reopen(json!({"type":"history"})).unwrap()["items"][0]["state"],
        "revoked"
    );
    assert!(reopen(authorize(&view)).is_err());
    assert!(!collect(&local, &op).ok);
}

#[tokio::test]
async fn r896_group_backup_recovery_and_audit_hold_no_display_names_or_reusable_authority() {
    let local = Local::new(PUBLIC_PROFILES);
    let (view, op) = ready(&local, &pair(&local)).await;
    let store = local.f.owner.store_guard().unwrap();
    let backup = local.f.temp.path().join("backup.db");
    store.backup_to_path(&backup).unwrap();
    let bytes = std::fs::read(&backup).unwrap();
    for marker in [
        "Atlas local",
        "Beacon lab",
        "127.0.0.1:5173",
        view["review"].as_str().unwrap(),
        &local.context,
    ] {
        assert!(!bytes.windows(marker.len()).any(|v| v == marker.as_bytes()));
    }
    private(
        &local,
        &serde_json::to_value(store.events_since("g", 0, 500).unwrap()).unwrap(),
    );
    let copy = Connection::open(backup).unwrap();
    assert_eq!(copy.query_row("SELECT COUNT(*) FROM settings WHERE key GLOB 'worker.session.*' OR key GLOB 'browser.profile.v1.*'",
        [],|r|r.get::<_,i64>(0)).unwrap(),0);
    recover(&store.conn, now_ms()).unwrap();
    for conn in [&copy, &store.conn] {
        let (state,policy,proof):(String,String,String)=conn.query_row(
            "SELECT r.state,a.policy,r.target_digest FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
             WHERE r.operation_id=?1 AND a.result=r.state",[&op],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!(state, "revoked");
        assert_eq!(policy, Scope::PublicProfiles.policy());
        assert_eq!(proof.len(), 64);
    }
    drop(store);
    assert!(!collect(&local, &op).ok);
    assert!(names(&local, authorize(&view)).is_err());
}
