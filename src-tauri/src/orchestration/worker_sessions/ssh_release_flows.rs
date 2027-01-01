//! All network exchanges use the separately ignored hosted suite.
//! These tests exercise approval, grant, lifecycle and actual CLI routing.
use super::*;
use sha2::{Digest, Sha256};

const BODY: &[u8] = b"version=2.14.7\nchannel=stable\nstatus=ready\n";

fn published() -> Value {
    let mut row = ssh::tests::entry(true);
    row["classification"] = json!("public");
    row["ssh"]["fileName"] = json!("release.txt");
    row["ssh"]["fileSha256"] = json!(hex::encode(Sha256::digest(BODY)));
    row["ssh"]["bytes"] = json!(BODY.len());
    row["ssh"]["publicRelease"] =
        json!({"format":"release-v1","rootModifiedSeconds":1234,"fileModifiedSeconds":1235});
    row
}

fn fixture() -> Fixture {
    let row = published();
    ssh::CATALOG.set(Some(json!([row]).to_string()));
    Fixture::setup(row, "synthetic-db-value")
}

fn read(op: &Operation) -> Value {
    json!({"action":SFTP_RELEASE,"operationId":op.id})
}

async fn sample(op: &Operation) -> Projection {
    ssh::sample(&op.approval, BODY).await.unwrap()
}

#[tokio::test]
async fn r641_release_is_separate_from_verification_and_only_the_original_worker_can_collect() {
    let f = fixture();
    assert!(single_plan("Codex", &[SFTP_RELEASE.into()]).unwrap());
    assert!(configured(SFTP_RELEASE));
    assert!(!configured(SFTP_VERIFY));
    assert!(!configured(REVISION));
    for option in [
        SFTP_VERIFY,
        REVISION,
        OBJECT_FIELDS,
        "worktree:write",
        "sftp.read",
    ] {
        assert!(single_plan("Codex", &[SFTP_RELEASE.into(), option.into()]).is_err());
    }
    let preview = f.remote_review().unwrap();
    assert_eq!(preview["target"]["ssh"], published()["ssh"]);
    assert_eq!(preview["target"]["classification"], "public");
    redacted(&preview);
    let previous = f.remote_cached(preview["review"].as_str().unwrap());
    let op = f.remote_operation();
    assert!(
        op.publish(op.sample_comparison(Scope::SftpVerify, true))
            .is_err()
    );
    assert!(
        op.publish(ssh::sample(&previous, BODY).await.unwrap())
            .is_err()
    );
    op.publish(sample(&op).await).unwrap();
    let result = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(result["action"], SFTP_RELEASE);
    assert!(result.get("version").is_none());
    for action in [
        SFTP_VERIFY,
        REVISION,
        OBJECT_FIELDS,
        "sftp.read",
        "sftp.write",
    ] {
        assert!(!f.invoke(json!({"action":action,"operationId":op.id})).ok);
    }
    for key in [
        "server",
        "host",
        "path",
        "principal",
        "root",
        "limit",
        "credential",
        "targetRef",
        "fileName",
        "bytes",
        "fields",
    ] {
        let mut invalid = read(&op);
        invalid[key] = json!("extra");
        assert!(!f.invoke(invalid).ok, "{key}");
    }
    let body = f.invoke(read(&op)).result.unwrap();
    assert_eq!(
        body,
        json!({"operationId":op.id,"action":SFTP_RELEASE,"version":"2.14.7","channel":"stable","status":"ready"})
    );
    redacted(&body);
    assert!(!f.invoke(read(&op)).ok);
    assert!(op.data.lock().unwrap().is_none());
    let history = f.remote_request(json!({"type":"history"})).unwrap();
    assert_eq!(history["items"][0]["state"], "consumed");
    redacted(&history);
    for token in [
        "2.14.7",
        "stable",
        "version=",
        "release.txt",
        "fileSha256",
        "release_reader",
        "targetRef",
        "localhost",
    ] {
        assert!(!history.to_string().contains(token));
    }
    assert_eq!(f.history(), json!([]));
}

#[tokio::test]
async fn r641_ordinary_verify_cannot_review_or_claim_published_content_for_the_same_resource() {
    let row = published();
    let mut ordinary = row.clone();
    ordinary["id"] = json!("equality");
    ordinary["classification"] = json!("internal");
    ordinary["ssh"]
        .as_object_mut()
        .unwrap()
        .remove("publicRelease");
    ssh::CATALOG.set(Some(json!([row, ordinary]).to_string()));
    let f = Fixture::setup(ordinary, "synthetic-db-value");
    let list = f.remote_request(json!({"type":"list"})).unwrap();
    assert_eq!(list["targets"].as_array().unwrap().len(), 1);
    assert_eq!(list["targets"][0]["id"], "equality");
    assert!(list["targets"][0]["ssh"].get("publicRelease").is_none());
    let hidden = catalog::for_endpoint(REMOTE)
        .unwrap()
        .into_iter()
        .find(|target| target.scope() == Scope::SftpRelease)
        .unwrap();
    assert!(
        f.remote_request(
            json!({"type":"review","targetRef":hidden.digest(),"route":{"mode":"direct"}})
        )
        .is_err()
    );
    let approved = f.remote_review().unwrap();
    assert!(
        f.remote_request(
            json!({"type":"start","review":approved["review"],"confirmed":true,
        "acknowledgePublicRelease":{"targetRef":approved["target"]["targetRef"],"confirmed":true}})
        )
        .is_err()
    );
    let op = f.remote_operation();
    assert!(ssh::sample(&op.approval, BODY).await.is_err());
    op.publish(ssh::comparison::projection(&op.approval, Scope::SftpVerify, true).unwrap())
        .unwrap();
    assert!(!f.invoke(read(&op)).ok);
    let answer = f
        .invoke(json!({"action":SFTP_VERIFY,"operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(
        answer,
        json!({"action":SFTP_VERIFY,"operationId":op.id,"matches":true})
    );
}

#[tokio::test]
async fn r641_missing_denied_or_replaced_public_consent_consumes_the_review_without_a_connection() {
    let f = fixture();
    assert!(f.command(json!({"type":"list"})).is_err());
    for mode in ["missing", "other", "false", "host"] {
        let preview = f.remote_review().unwrap();
        let mut cmd = json!({"type":"start","confirmed":true,"review":preview["review"]});
        if mode != "missing" {
            cmd["acknowledgePublicRelease"] =
                json!({"targetRef":preview["target"]["targetRef"],"confirmed":mode!="false"});
        }
        if mode == "other" {
            cmd["acknowledgePublicRelease"]["targetRef"] = json!("d".repeat(64));
        }
        if mode == "host" {
            cmd["acknowledgeHostChange"] = json!(true);
        }
        assert!(f.remote_request(cmd).is_err());
        assert!(
            f.remote_request(json!({"type":"dismiss","review":preview["review"]}))
                .is_err()
        );
        assert!(
            f.owner
                .worker_sessions
                .find(f.dispatch())
                .unwrap()
                .is_none()
        );
    }
    for malformed in [
        Value::Null,
        json!(true),
        json!({"confirmed":true}),
        json!({"confirmed":true,"targetRef":"x","path":"x"}),
    ] {
        let cmd = json!({"type":"start","confirmed":true,"review":"ignored","acknowledgePublicRelease":malformed});
        assert!(
            serde_json::from_value::<Request>(
                json!({"generation":"g","taskId":f.task,"dispatchId":f.dispatch(),"command":cmd})
            )
            .is_err()
        );
    }
    let preview = f.remote_review().unwrap();
    assert_eq!(
        f.remote_request(json!({"type":"dismiss","review":preview["review"]}))
            .unwrap()["status"],
        "dismissed"
    );
    assert!(
        f.remote_request(json!({"type":"history"})).unwrap()["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn r641_cancel_changed_pin_or_vault_and_replaced_source_prevent_delivery() {
    let f = fixture();
    let first = f.remote_operation();
    let stop = CancellationToken::new();
    stop.cancel();
    assert!(matches!(
        engine::read(first.approval.clone(), stop).await,
        Err(Failure::Cancelled)
    ));
    let pending = sample(&first).await;
    assert_eq!(
        f.remote_request(json!({"type":"cancel","operationId":first.id}))
            .unwrap()["status"],
        "cancelling"
    );
    assert!(first.publish(pending).is_err());
    first.finish("unconfirmed");
    let second = f.remote_operation();
    second.publish(sample(&second).await).unwrap();
    let mut changed = published();
    changed["ssh"]["publicRelease"]["rootModifiedSeconds"] = json!(1236);
    ssh::CATALOG.set(Some(json!([changed]).to_string()));
    assert!(!f.invoke(read(&second)).ok);
    second.finish("revoked");
    ssh::CATALOG.set(Some(json!([published()]).to_string()));
    let third = f.remote_operation();
    third.publish(sample(&third).await).unwrap();
    f.vault.update(CREDENTIAL, "replacement").unwrap();
    assert!(!f.invoke(read(&third)).ok);
    third.finish("revoked");
    let last = f.remote_operation();
    last.publish(sample(&last).await).unwrap();
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(last.stop.is_cancelled());
    assert!(last.data.lock().unwrap().is_none());
    assert!(!f.invoke(read(&last)).ok);
}

#[tokio::test]
async fn r641_new_host_warning_and_revoked_lease_each_retire_ready_public_release() {
    for cause in ["host", "grant", "lease"] {
        let f = fixture();
        let active = f.remote_operation();
        active.publish(sample(&active).await).unwrap();
        if cause == "host" {
            ssh::tests::present_other_key(&active.approval).await;
        } else if cause == "lease" {
            assert_eq!(f.owner.leases.revoke_for_dispatch(f.dispatch()), 1);
        } else {
            let s = f.owner.store_guard().unwrap();
            let count = s
                .conn
                .execute(
                    "UPDATE grants SET revoked_at=?1 WHERE dispatch_id=?2",
                    rusqlite::params![now_ms(), f.dispatch()],
                )
                .unwrap();
            assert_eq!(count, 1);
        }
        assert!(active.ensure_current().is_err());
        assert!(!f.invoke(read(&active)).ok);
        active.finish("revoked");
        if cause == "host" {
            let next = f.remote_review().unwrap();
            assert_eq!(next["hostChanged"], true);
            let cmd = json!({"type":"start","confirmed":true,"review":next["review"],
                "acknowledgePublicRelease":{"targetRef":next["target"]["targetRef"],"confirmed":true}});
            assert!(f.remote_request(cmd).is_err());
        }
    }
}

#[tokio::test]
async fn r641_snapshot_and_recovery_revoke_release_and_record_only_terminal_audit_state() {
    for ready in [false, true] {
        let f = fixture();
        let op = f.remote_operation();
        if ready {
            op.publish(sample(&op).await).unwrap();
        }
        let path = f.temp.path().join("snapshot.db");
        f.owner
            .store_guard()
            .unwrap()
            .backup_to_path(&path)
            .unwrap();
        let copy = Connection::open(&path).unwrap();
        {
            let s = f.owner.store_guard().unwrap();
            recover(&s.conn, now_ms()).unwrap();
            for db in [&s.conn, &copy] {
                let (state,result,policy):(String,String,String)=db.query_row(
                    "SELECT state,result,policy FROM worker_session_receipts JOIN audit_log USING(operation_id)
                       WHERE operation_id=?1",[&op.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
                assert_eq!(state, if ready { "revoked" } else { "interrupted" });
                assert_eq!(result, state);
                assert_eq!(policy, "worker.session.sftp.release.v1");
            }
        }
        assert!(!f.invoke(read(&op)).ok);
    }
}
