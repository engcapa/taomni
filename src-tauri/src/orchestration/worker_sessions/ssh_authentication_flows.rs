//! Real local session, writer, Vault, lease and admission. A typed driver
//! outcome exercises only the receipt transition. No socket, host or OTP.
use super::*;
use crate::plugin::PluginRegistry;
use std::sync::atomic::{AtomicBool, Ordering};

const ACCOUNT: &str = "d27c7170-ec73-46af-8a42-66d0a6b6cac7";

fn entry() -> Value {
    let mut row = ssh::tests::entry(false);
    row["ssh"]["authenticator"] = json!({"scheme":"totp-v1","accountId":ACCOUNT});
    row
}

fn fixture() -> Fixture {
    let row = entry();
    ssh::CATALOG.set(Some(json!([row]).to_string()));
    Fixture::setup(row, "synthetic-db-value")
}

fn request(f: &Fixture, cmd: Value) -> Value {
    json!({"generation":"g","subscriptionId":f.owner.subscribe("main").unwrap().subscription_id,"taskId":f.task,"dispatchId":f.dispatch(),"command":cmd})
}

fn apply(f: &Fixture, raw: Value) -> Result<Value> {
    let auth: authentication::Request = serde_json::from_value(raw).map_err(|_| denied())?;
    auth.apply(
        &f.owner,
        f.owner.vault_epoch(),
        Arc::new(PluginRegistry::new(f.temp.path().join("plugins"))),
        f.temp.path().into(),
    )
}

fn review(f: &Fixture, op: &Operation) -> Result<Value> {
    apply(
        f,
        request(
            f,
            json!({"type":"reviewAuthentication","operationId":op.id}),
        ),
    )
}

fn consent(f: &Fixture, view: &Value) -> Value {
    json!({"generation":"g","taskId":f.task,"dispatchId":f.dispatch(),"subscriptionId":view["subscriptionId"],"command":
        {"type":"authorizeAuthentication","operationId":view["operationId"],
        "consent":{"view":view["view"],"roundId":view["roundId"],"targetRef":view["target"]["targetRef"],
        "expiresAtMs":view["expiresAtMs"],"confirmed":true}}})
}

fn history(f: &Fixture) -> Value {
    let history = f.remote_request(json!({"type":"history"})).unwrap();
    redacted(&history);
    for secret in [
        ACCOUNT,
        "roundId",
        "localhost",
        "verification",
        "view",
        "release_reader",
        "SHA256",
    ] {
        assert!(!history.to_string().contains(secret));
    }
    history["items"][0]["state"].clone()
}

fn begin(
    f: &Fixture,
) -> (
    Arc<Operation>,
    Arc<AtomicBool>,
    authentication::Waiting,
    Value,
) {
    let op = f.remote_operation();
    let key = Arc::new(AtomicBool::new(true));
    let wait = authentication::begin(&op, key.clone()).unwrap();
    let view = review(f, &op).unwrap();
    (op, key, wait, view)
}

fn read(op: &Operation) -> Value {
    json!({"action":REVISION,"operationId":op.id})
}

#[test]
fn r746_only_an_exclusive_revision_principal_can_enroll_a_canonical_account() {
    let parse = |rows: Value| catalog::parse(&rows.to_string());
    let pin = parse(json!([entry()])).unwrap().remove(0);
    assert_eq!(pin.account_label(), "release_reader@localhost:22");
    assert_eq!(pin.authenticator_id(), Some(ACCOUNT));
    let view = pin.preview();
    assert_eq!(view["ssh"]["authenticator"], "totp-v1");
    redacted(&view);
    assert!(!view.to_string().contains(ACCOUNT));
    for bad in [
        Value::Null,
        json!({}),
        json!({"scheme":"hotp","accountId":ACCOUNT}),
        json!({"scheme":"totp-v1","accountId":ACCOUNT,"otp":"unexpected"}),
        json!({"scheme":"totp-v1","accountId":CREDENTIAL}),
        json!({"scheme":"totp-v1","accountId":SESSION}),
        json!({"scheme":"totp-v1","accountId":ACCOUNT.to_uppercase()}),
    ] {
        let mut row = entry();
        row["ssh"]["authenticator"] = bad;
        assert!(parse(json!([row])).is_err());
    }
    let mut sftp = ssh::tests::entry(true);
    sftp["ssh"]["authenticator"] = entry()["ssh"]["authenticator"].clone();
    assert!(parse(json!([sftp])).is_err());
    let mut alternate = ssh::tests::entry(false);
    alternate["id"] = "other".into();
    alternate["sessionId"] = Uuid::new_v4().to_string().into();
    alternate["credentialId"] = Uuid::new_v4().to_string().into();
    assert!(parse(json!([entry(), alternate])).is_err());
    alternate["principal"] = "other_reader".into();
    assert!(parse(json!([entry(), alternate])).is_ok());
    alternate["ssh"]["authenticator"] = entry()["ssh"]["authenticator"].clone();
    assert!(parse(json!([entry(), alternate])).is_err());
}

#[tokio::test]
async fn r746_no_mfa_from_arbitrary_worker_messages_an_ordinary_pin_or_an_unchecked_connection() {
    for sftp in [false, true] {
        let f = remote(sftp);
        let op = f.remote_operation();
        assert!(authentication::begin(&op, Arc::new(AtomicBool::new(true))).is_err());
        assert!(review(&f, &op).is_err());
        op.finish("cancelled");
    }
    let f = fixture();
    let op = f.remote_operation();
    assert!(authentication::begin(&op, Arc::new(AtomicBool::new(false))).is_err());
    assert!(review(&f, &op).is_err());
    assert!(
        op.publish(op.sample_comparison(Scope::SshRevision, true))
            .is_err()
    );
    let raw = request(
        &f,
        json!({"type":"reviewAuthentication","operationId":op.id}),
    );
    assert!(serde_json::from_value::<Request>(raw.clone()).is_err());
    assert!(
        authentication::execute(
            f.owner.clone(),
            "detached",
            Arc::new(PluginRegistry::new(f.temp.path())),
            f.temp.path().into(),
            serde_json::from_value(raw).unwrap()
        )
        .await
        .is_err()
    );
    for action in [
        "mfa.authorize_authentication",
        "reviewAuthentication",
        "authorizeAuthentication",
    ] {
        assert!(!f.invoke(json!({"action":action,"operationId":op.id})).ok);
    }
    assert_eq!(history(&f), "reading");
}

#[tokio::test]
async fn r746_review_rotation_and_consumption_are_bound_to_the_live_operation_and_owner_only() {
    let f = fixture();
    let (op, key, wait, first) = begin(&f);
    assert_eq!(history(&f), "awaitingAuthentication");
    assert!(authentication::begin(&op, key.clone()).is_err());
    redacted(&first);
    assert!(!first.to_string().contains(ACCOUNT));
    assert_eq!(first["moduleVersion"], "0.1.6");
    let status = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(status["state"], "reading");
    assert_eq!(status.as_object().unwrap().len(), 4);
    let second = review(&f, &op).unwrap();
    assert_eq!(first["roundId"], second["roundId"]);
    assert_ne!(first["view"], second["view"]);
    assert!(apply(&f, consent(&f, &first)).is_err());
    let valid = consent(&f, &second);
    for path in [
        "/generation",
        "/subscriptionId",
        "/taskId",
        "/dispatchId",
        "/command/operationId",
        "/command/consent/targetRef",
        "/command/consent/view",
        "/command/consent/roundId",
        "/command/consent/expiresAtMs",
        "/command/consent/confirmed",
    ] {
        let mut bad = valid.clone();
        *bad.pointer_mut(path).unwrap() = match path {
            "/command/consent/expiresAtMs" => json!(1),
            "/command/consent/confirmed" => json!(false),
            _ => Uuid::new_v4().to_string().into(),
        };
        assert!(apply(&f, bad).is_err(), "{path}");
    }
    let mut extra = valid.clone();
    extra["command"]["consent"]["code"] = "no".into();
    assert!(apply(&f, extra).is_err());
    let sent = apply(&f, valid.clone()).unwrap();
    assert_eq!(sent["status"], "authenticating");
    redacted(&sent);
    assert!(review(&f, &op).is_err());
    assert!(apply(&f, valid).is_err());
    assert_eq!(history(&f), "authenticating");
    assert!(
        op.publish(op.sample_comparison(Scope::SshRevision, true))
            .is_err()
    );
    assert!(!f.invoke(read(&op)).ok);
    wait.verify_driver_outcome(&op).unwrap();
    assert_eq!(history(&f), "reading");
    op.publish(ssh::comparison::projection(&op.approval, Scope::SshRevision, true).unwrap())
        .unwrap();
    let reply = f.invoke(read(&op)).result.unwrap();
    assert_eq!(reply["matches"], true);
    assert_eq!(reply.as_object().unwrap().len(), 4);
    redacted(&reply);
    assert_eq!(history(&f), "consumed");
    assert!(!f.invoke(read(&op)).ok);
}

#[tokio::test]
async fn r746_cancellation_revocation_and_host_changes_block_an_approved_but_unused_answer() {
    for change in [
        "cancel",
        "host",
        "trust",
        "grant",
        "vault",
        "catalog",
        "lease",
        "credential",
        "audit",
    ] {
        let f = fixture();
        let (op, key, wait, view) = begin(&f);
        apply(&f, consent(&f, &view)).unwrap();
        match change {
            "cancel" => {
                f.remote_request(json!({"type":"cancel","operationId":op.id}))
                    .unwrap();
            }
            "host" => key.store(false, Ordering::Release),
            "trust" => ssh::tests::present_other_key(&op.approval).await,
            "grant" => {
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute("UPDATE grants SET revoked_at=1", [])
                    .unwrap();
            }
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "catalog" => ssh::CATALOG.set(Some(json!([ssh::tests::entry(false)]).to_string())),
            "lease" => assert_eq!(f.owner.leases.revoke_for_dispatch(f.dispatch()), 1),
            "credential" => {
                f.vault.update(CREDENTIAL, "other").unwrap();
            }
            _ => {
                f.owner.store_guard().unwrap().conn.execute(
                "UPDATE audit_log SET result='other' WHERE policy='mfa.authorize_authentication'",[]).unwrap();
            }
        }
        assert!(wait.verify_driver_outcome(&op).is_err(), "{change}");
        assert!(
            op.publish(op.sample_comparison(Scope::SshRevision, true))
                .is_err(),
            "{change}"
        );
        assert!(!f.invoke(read(&op)).ok);
        op.finish("revoked");
    }
}

#[tokio::test]
async fn r746_rollback_and_reader_loss_never_leave_a_reusable_or_accepted_authorization() {
    let f = fixture();
    let (op, _, wait, view) = begin(&f);
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch(
            "CREATE TRIGGER fail_mfa BEFORE UPDATE ON audit_log WHEN NEW.result='authenticating'
          BEGIN SELECT RAISE(ABORT,'deny'); END;",
        )
        .unwrap();
    assert!(apply(&f, consent(&f, &view)).is_err());
    assert_eq!(history(&f), "awaitingAuthentication");
    let count: i64 = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE policy='mfa.authorize_authentication'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    drop(wait);
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch("DROP TRIGGER fail_mfa")
        .unwrap();
    assert!(review(&f, &op).is_err());
    assert!(apply(&f, consent(&f, &view)).is_err());
    op.finish("revoked");
}

#[tokio::test]
async fn r746_restart_and_duplicate_proofs_invalidate_even_a_ready_revision() {
    for mode in ["restart", "duplicate", "delete"] {
        let f = fixture();
        let (op, _, wait, view) = begin(&f);
        apply(&f, consent(&f, &view)).unwrap();
        if mode == "restart" {
            let s = f.owner.store_guard().unwrap();
            receipts::recover(&s.conn, now_ms()).unwrap();
            let decision: String = s
                .conn
                .query_row(
                    "SELECT decision FROM audit_log WHERE policy='mfa.authorize_authentication'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(decision, "interrupted");
            drop(s);
            assert!(wait.verify_driver_outcome(&op).is_err());
            assert_eq!(history(&f), "interrupted");
        } else {
            wait.verify_driver_outcome(&op).unwrap();
            op.publish(
                ssh::comparison::projection(&op.approval, Scope::SshRevision, true).unwrap(),
            )
            .unwrap();
            f.owner
                .store_guard()
                .unwrap()
                .conn
                .execute_batch(if mode == "duplicate" {
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                 SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log
                 WHERE policy='mfa.authorize_authentication'"
                } else {
                    "DELETE FROM audit_log WHERE policy='mfa.authorize_authentication'"
                })
                .unwrap();
        }
        assert!(!f.invoke(read(&op)).ok);
        assert!(apply(&f, consent(&f, &view)).is_err());
        op.finish("revoked");
    }
}

#[tokio::test]
async fn r746_reopening_the_main_window_never_inherits_an_earlier_factor_decision() {
    for withdraw_before in [true, false] {
        let f = fixture();
        let (op, _, wait, view) = begin(&f);
        let msg = consent(&f, &view);
        if !withdraw_before {
            apply(&f, msg.clone()).unwrap();
        }
        assert!(
            f.owner
                .unsubscribe(view["subscriptionId"].as_str().unwrap())
        );
        let mut other = msg.clone();
        other["subscriptionId"] = f.owner.subscribe("main").unwrap().subscription_id.into();
        assert!(apply(&f, other).is_err());
        assert!(apply(&f, msg).is_err());
        assert!(wait.verify_driver_outcome(&op).is_err());
        assert!(
            op.publish(op.sample_comparison(Scope::SshRevision, true))
                .is_err()
        );
    }
}

#[tokio::test]
async fn r1586_factor_wait_allows_status_but_never_reopens_a_credential_read() {
    for submit in [false, true] {
        let f = fixture();
        let (op, _key, _waiting, view) = begin(&f);
        if submit {
            apply(&f, consent(&f, &view)).unwrap();
        }
        let status = json!({"action":"session.get","operationId":op.id});
        assert_eq!(f.invoke(status.clone()).result.unwrap()["state"], "reading");
        op.ensure_current().unwrap();
        assert!(ssh::reading_id(&op.approval).is_err());
        assert!(
            op.publish(op.sample_comparison(Scope::SshRevision, true))
                .is_err()
        );
        assert_eq!(
            f.owner
                .store_guard()
                .unwrap()
                .conn
                .execute(
                    "UPDATE audit_log SET result='reading' WHERE operation_id=?1",
                    [&op.id]
                )
                .unwrap(),
            1
        );
        assert!(op.ensure_current().is_err());
        assert!(ssh::reading_id(&op.approval).is_err());
        assert!(!f.invoke(status).ok);
        assert!(!f.invoke(read(&op)).ok);
    }
}
