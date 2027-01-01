//! Exercise real grant, account, audit and receipt transitions. Only the
//! SSH transport is isolated from these tests. Native covers two sessions.
use super::*;
use sha2::{Digest, Sha256};

const BODY: &str = "This public bulletin contains <b>plain</b> text.\n第二段公开说明\n";

fn row() -> Value {
    let mut t = ssh::tests::entry(true);
    t["classification"] = json!("public");
    t["ssh"]["fileName"] = json!("public.txt");
    t["ssh"]["bytes"] = json!(BODY.len());
    t["ssh"]["fileSha256"] = json!(hex::encode(Sha256::digest(BODY.as_bytes())));
    t["ssh"]["publicText"] =
        json!({"format":"public-text-v1","rootModifiedSeconds":1201,"fileModifiedSeconds":1202});
    t
}
fn fixture() -> Fixture {
    let target = row();
    ssh::CATALOG.set(Some(json!([target]).to_string()));
    Fixture::setup(target, "synthetic-db-value")
}
fn read(op: &Operation) -> Value {
    json!({"operationId":op.id,"action":SFTP_TEXT})
}
fn review(op: &Operation) -> Value {
    json!({"type":"previewPublicText","operationId":op.id})
}
fn handoff(view: &Value) -> Value {
    json!({"type":"authorizePublicText","operationId":view["operationId"],"consent":{
        "view":view["view"],"targetRef":view["target"]["targetRef"],
        "bytes":view["bytes"],"sha256":view["sha256"],"confirmed":true,"authorizeRecheck":true}})
}
async fn capture(op: &Operation, root: u64) -> Projection {
    ssh::public_text::sample(&op.approval, BODY.as_bytes(), root)
        .await
        .unwrap()
}

fn history(f: &Fixture) -> Value {
    let h = f.remote_request(json!({"type":"history"})).unwrap();
    redacted(&h);
    let raw = h.to_string();
    for secret in [
        "public.txt",
        "public bulletin",
        "第二段公开说明",
        "localhost",
        "release_reader",
        "sha256",
    ] {
        assert!(!raw.contains(secret));
    }
    h["items"][0]["state"].clone()
}

fn status(f: &Fixture, op: &Operation, state: &str) {
    let item = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(item["state"], state);
    assert_eq!(item["action"], SFTP_TEXT);
    assert_eq!(item.as_object().unwrap().len(), 4);
}

async fn stage(f: &Fixture) -> (Arc<Operation>, Value) {
    let op = f.remote_operation();
    op.hold_public_text(capture(&op, 400).await).unwrap();
    assert_eq!(history(f), "awaitingText");
    status(f, &op, "reading");
    assert!(op.take_authorized_text().unwrap().is_none());
    let view = f.remote_request(review(&op)).unwrap();
    assert_eq!(view["text"], BODY);
    assert_eq!(view["agentId"], "Codex");
    assert_eq!(view["target"]["ssh"], row()["ssh"]);
    assert_eq!(view["bytes"], BODY.len());
    assert_eq!(view["sha256"], row()["ssh"]["fileSha256"]);
    assert_eq!(view["expiresAtMs"], op.expires);
    assert_eq!(view["operationId"], op.id);
    redacted(&view);
    (op, view)
}

async fn confirm(f: &Fixture, op: &Operation, view: &Value) -> Box<ssh::public_text::Text> {
    let request = handoff(view);
    assert!(f.command(request.clone()).is_err());
    let receipt = f.remote_request(request.clone()).unwrap();
    assert_eq!(receipt["status"], "checkingText");
    assert_eq!(receipt["operationId"], op.id);
    assert_eq!(receipt["targetRef"], view["target"]["targetRef"]);
    assert_eq!(receipt["view"], view["view"]);
    assert!(receipt.get("text").is_none());
    assert!(f.remote_request(request).is_err());
    assert!(f.remote_request(review(op)).is_err());
    assert_eq!(history(f), "checkingText");
    status(f, op, "reading");
    assert!(!f.invoke(read(op)).ok);
    op.take_authorized_text().unwrap().unwrap()
}

async fn release(f: &Fixture) -> Arc<Operation> {
    let (op, view) = stage(f).await;
    let held = confirm(f, &op, &view).await;
    assert!(op.take_authorized_text().is_err());
    let fresh = held
        .checked(&op.id, &op.approval, capture(&op, 400).await)
        .unwrap();
    op.publish(fresh).unwrap();
    assert_eq!(history(f), "ready");
    status(f, &op, "ready");
    op
}

#[tokio::test]
async fn r731_public_text_is_a_dedicated_scope_and_legacy_start_never_opens_a_session() {
    let f = fixture();
    assert!(single_plan("Codex", &[SFTP_TEXT.into()]).unwrap());
    assert!(configured(SFTP_TEXT));
    for action in [SFTP_VERIFY, SFTP_RELEASE, REVISION, "worktree:write"] {
        assert!(!configured(action));
        assert!(single_plan("Codex", &[SFTP_TEXT.into(), action.into()]).is_err());
    }
    let list = f.remote_request(json!({"type":"list"})).unwrap();
    let target = list["targets"][0].clone();
    assert_eq!(target["classification"], "public");
    for mode in [
        "missing",
        "release",
        "target",
        "denied",
        "host",
        "unrelated",
    ] {
        let preview = f.remote_review().unwrap();
        let mut request = json!({"type":"start","confirmed":true,"review":preview["review"]});
        let ack = json!({"targetRef":target["targetRef"],"confirmed":true});
        match mode {
            "missing" => {}
            "release" => request["acknowledgePublicRelease"] = ack,
            "target" => {
                request["acknowledgePublicText"] =
                    json!({"targetRef":"a".repeat(64),"confirmed":true})
            }
            "denied" => {
                request["acknowledgePublicText"] =
                    json!({"targetRef":target["targetRef"],"confirmed":false})
            }
            "host" => {
                request["acknowledgePublicText"] = ack;
                request["acknowledgeHostChange"] = json!(true);
            }
            _ => {
                request["acknowledgePublicText"] = ack.clone();
                request["acknowledgePublicRelease"] = ack;
            }
        }
        assert!(f.remote_request(request).is_err());
        assert!(
            f.remote_request(json!({"type":"dismiss","review":preview["review"]}))
                .is_err()
        );
    }
    assert_eq!(
        f.remote_request(json!({"type":"history"})).unwrap()["items"],
        json!([])
    );
    let op = f.remote_operation();
    assert!(op.publish(capture(&op, 400).await).is_err());
    assert!(
        op.publish(op.sample_comparison(Scope::SftpVerify, true))
            .is_err()
    );
    assert!(
        op.hold_public_text(op.sample_comparison(Scope::SftpVerify, true))
            .is_err()
    );
    assert!(ssh::sample(&op.approval, BODY.as_bytes()).await.is_err());
    assert!(f.remote_request(review(&op)).is_err());
    op.finish("cancelled");
}

#[tokio::test]
async fn r731_original_lease_collects_once_after_a_fresh_view_decision_and_independent_second_read()
{
    let f = fixture();
    let op = release(&f).await;
    for deny in [
        SFTP_VERIFY,
        SFTP_RELEASE,
        REVISION,
        "sftp.download",
        "sftp.read",
    ] {
        assert!(!f.invoke(json!({"action":deny,"operationId":op.id})).ok);
    }
    for field in [
        "host",
        "port",
        "principal",
        "credential",
        "path",
        "root",
        "text",
        "output",
        "bytes",
        "format",
        "url",
        "targetRef",
    ] {
        let mut request = read(&op);
        request[field] = json!("extra");
        assert!(!f.invoke(request).ok);
    }
    assert!(
        !f.invoke(json!({"action":SFTP_TEXT,"operationId":Uuid::new_v4().to_string()}))
            .ok
    );
    let result = f.invoke(read(&op)).result.unwrap();
    redacted(&result);
    assert_eq!(
        result,
        json!({"action":SFTP_TEXT,"operationId":op.id,"bytes":BODY.len(),
        "sha256":row()["ssh"]["fileSha256"],"untrustedPublicText":BODY})
    );
    assert!(op.data.lock().unwrap().is_none() && op.stop.is_cancelled());
    assert!(!f.invoke(read(&op)).ok);
    assert_eq!(history(&f), "consumed");
    assert!(f.remote_request(review(&op)).is_err());
    assert!(
        f.remote_request(json!({"type":"cancel","operationId":op.id}))
            .is_err()
    );
}

#[tokio::test]
async fn r731_reopening_rotates_the_private_ticket_and_each_confirmation_field_is_mandatory() {
    let f = fixture();
    let (op, first) = stage(&f).await;
    assert!(!f.invoke(read(&op)).ok);
    let newer = f.remote_request(review(&op)).unwrap();
    assert_ne!(first["view"], newer["view"]);
    assert!(f.remote_request(handoff(&first)).is_err());
    let valid = handoff(&newer);
    for (name, value) in [
        ("view", json!(Uuid::new_v4().to_string())),
        ("bytes", json!(43)),
        ("targetRef", json!("f".repeat(64))),
        ("sha256", json!("e".repeat(64))),
        ("confirmed", json!(false)),
        ("authorizeRecheck", json!(false)),
    ] {
        let mut bad = valid.clone();
        bad["consent"][name] = value;
        assert!(f.remote_request(bad).is_err(), "{name}");
        let mut missing = valid.clone();
        missing["consent"].as_object_mut().unwrap().remove(name);
        assert!(
            serde_json::from_value::<Request>(json!({"generation":"g","taskId":f.task,
            "dispatchId":f.dispatch(),"command":missing}))
            .is_err()
        );
    }
    for key in ["text", "path", "body", "principal", "credentialId"] {
        let mut wrong = valid.clone();
        wrong["consent"][key] = json!("caller");
        assert!(
            serde_json::from_value::<Request>(json!({"generation":"g","taskId":f.task,
            "dispatchId":f.dispatch(),"command":wrong}))
            .is_err()
        );
    }
    let mut bad = valid.clone();
    bad["operationId"] = json!(Uuid::new_v4().to_string());
    assert!(f.remote_request(bad).is_err());
    assert_eq!(history(&f), "awaitingText");
    assert!(!f.invoke(read(&op)).ok);
    let _ = confirm(&f, &op, &newer).await;
    op.finish("revoked");
}

#[tokio::test]
async fn r731_withdrawal_covers_pending_rechecking_and_unclaimed_states_without_replay() {
    for stage_no in 0..3 {
        let f = fixture();
        let (op, view) = stage(&f).await;
        let pending = if stage_no > 0 {
            let checked = confirm(&f, &op, &view).await;
            let fresh = checked
                .checked(&op.id, &op.approval, capture(&op, 400).await)
                .unwrap();
            if stage_no == 2 {
                op.publish(fresh).unwrap();
                None
            } else {
                Some(fresh)
            }
        } else {
            None
        };
        let cancelled = f
            .remote_request(json!({"type":"cancel","operationId":op.id}))
            .unwrap();
        assert_eq!(
            cancelled["status"],
            if stage_no == 1 {
                "cancelling"
            } else {
                "revoked"
            }
        );
        assert!(op.stop.is_cancelled());
        if let Some(late) = pending {
            assert!(op.publish(late).is_err());
        }
        assert!(f.remote_request(handoff(&view)).is_err());
        assert!(!f.invoke(read(&op)).ok);
        assert!(op.data.lock().unwrap().is_none());
        op.finish("cancelled");
        assert_eq!(
            history(&f),
            if stage_no == 1 {
                "cancelled"
            } else {
                "revoked"
            }
        );
    }
}

#[tokio::test]
async fn r731_a_second_read_checks_all_identity_permissions_lease_and_both_audit_decisions() {
    for fault in [
        "root",
        "credential",
        "catalog",
        "host",
        "lease",
        "grant",
        "original",
        "second",
        "duplicate",
        "vault",
    ] {
        let f = fixture();
        let (op, view) = stage(&f).await;
        let held = confirm(&f, &op, &view).await;
        let second = capture(&op, if fault == "root" { 404 } else { 400 }).await;
        let result = held.checked(&op.id, &op.approval, second);
        if fault == "root" {
            assert!(result.is_err());
        } else {
            match fault {
                "credential" => {
                    f.vault.update(CREDENTIAL, "replacement").unwrap();
                }
                "catalog" => {
                    let mut source = row();
                    source["ssh"]["publicText"]["rootModifiedSeconds"] = json!(1321);
                    ssh::CATALOG.set(Some(json!([source]).to_string()));
                }
                "host" => ssh::tests::present_other_key(&op.approval).await,
                "lease" => {
                    assert_eq!(f.owner.leases.revoke_for_dispatch(f.dispatch()), 1);
                }
                "vault" => {
                    f.owner.on_vault_locked(now_ms()).unwrap();
                }
                mode => {
                    let db = f.owner.store_guard().unwrap();
                    db.conn.execute_batch(match mode{
                        "grant"=>"UPDATE grants SET revoked_at=1",
                        "original"=>"UPDATE audit_log SET decision='revoked' WHERE result='checkingText'",
                        "duplicate"=>"INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                           SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log
                           WHERE policy='worker.session.sftp.text.handoff.v1'",
                        _=>"DELETE FROM audit_log WHERE policy='worker.session.sftp.text.handoff.v1'"
                    }).unwrap();
                }
            }
            assert!(op.publish(result.unwrap()).is_err(), "{fault}");
        }
        assert!(!f.invoke(read(&op)).ok);
        op.finish("revoked");
    }
}

#[tokio::test]
async fn r731_restored_or_reopened_profiles_have_no_public_text_or_reusable_delivery() {
    for stage_no in 0..3 {
        let f = fixture();
        let (op, view) = stage(&f).await;
        if stage_no > 0 {
            let held = confirm(&f, &op, &view).await;
            if stage_no == 2 {
                let next = held
                    .checked(&op.id, &op.approval, capture(&op, 400).await)
                    .unwrap();
                op.publish(next).unwrap();
            }
        }
        let path = f.temp.path().join("copy.db");
        f.owner
            .store_guard()
            .unwrap()
            .backup_to_path(&path)
            .unwrap();
        let backup = Connection::open(&path).unwrap();
        {
            let s = f.owner.store_guard().unwrap();
            recover(&s.conn, now_ms()).unwrap();
            for db in [&s.conn, &backup] {
                let (state,result):(String,String)=db.query_row(
                    "SELECT state,result FROM worker_session_receipts JOIN audit_log USING(operation_id)
                    WHERE operation_id=?1",[&op.id],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
                assert_eq!(
                    state,
                    if stage_no == 2 {
                        "revoked"
                    } else {
                        "interrupted"
                    }
                );
                assert_eq!(result, state);
                let logged:String=db.query_row("SELECT group_concat(value) FROM (
                    SELECT result AS value FROM audit_log UNION ALL SELECT projection_json FROM events
                    UNION ALL SELECT value_json FROM settings)",[],|r|r.get(0)).unwrap();
                for bad in [
                    view["view"].as_str().unwrap(),
                    view["sha256"].as_str().unwrap(),
                    "public bulletin",
                    "第二段公开说明",
                    "public.txt",
                    "release_reader",
                    "synthetic-db-value",
                ] {
                    assert!(!logged.contains(bad));
                }
            }
        }
        assert!(f.remote_request(review(&op)).is_err());
        assert!(f.remote_request(handoff(&view)).is_err());
        assert!(!f.invoke(read(&op)).ok);
        op.finish("revoked");
    }
}

#[tokio::test]
async fn r731_a_pinned_public_body_cannot_echo_the_private_session_or_actual_vault_password() {
    let source = row();
    for field in [
        "synthetic-db-value",
        "SYnThetic-dB-Value",
        SESSION,
        CREDENTIAL,
        "localhost",
        "release_reader",
        source["ssh"]["hostKeySha256"].as_str().unwrap(),
    ] {
        let body = format!("Ordinary bulletin\n{field}\n");
        let mut target = row();
        target["ssh"]["bytes"] = json!(body.len());
        target["ssh"]["fileSha256"] = json!(hex::encode(Sha256::digest(body.as_bytes())));
        ssh::CATALOG.set(Some(json!([target]).to_string()));
        let f = Fixture::setup(target, "synthetic-db-value");
        let op = f.remote_operation();
        assert!(matches!(
            ssh::public_text::sample(&op.approval, body.as_bytes(), 400).await,
            Err(Failure::Failed)
        ));
        assert!(op.data.lock().unwrap().is_none());
        assert!(f.remote_request(review(&op)).is_err());
        assert!(!f.invoke(read(&op)).ok);
        op.finish("failed");
        assert_eq!(history(&f), "failed");
    }
}

#[tokio::test]
async fn r1587_status_does_not_grant_a_second_read_or_release_a_held_body() {
    let f = fixture();
    let (op, view) = stage(&f).await;
    op.ensure_current().unwrap();
    assert!(ssh::reading_id(&op.approval).is_err());
    f.remote_request(handoff(&view)).unwrap();
    op.ensure_current().unwrap();
    assert!(ssh::reading_id(&op.approval).is_err());
    let held = op.take_authorized_text().unwrap().unwrap();
    status(&f, &op, "reading");
    assert_eq!(ssh::reading_id(&op.approval).unwrap(), op.id);
    assert!(!f.invoke(read(&op)).ok);
    let fresh = held
        .checked(&op.id, &op.approval, capture(&op, 400).await)
        .unwrap();
    assert_eq!(
        f.owner
            .store_guard()
            .unwrap()
            .conn
            .execute(
                "DELETE FROM audit_log WHERE policy='worker.session.sftp.text.handoff.v1'",
                []
            )
            .unwrap(),
        1
    );
    assert!(ssh::reading_id(&op.approval).is_err());
    assert!(op.ensure_current().is_err());
    assert!(op.publish(fresh).is_err());
    assert!(!f.invoke(read(&op)).ok);
}
