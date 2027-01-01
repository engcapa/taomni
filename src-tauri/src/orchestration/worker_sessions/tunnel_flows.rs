//! Exercise the live grant, request, receipt, revocation and delivery layers.
//! No active socket or remote connection is needed for these unit tests.
use super::*;
use crate::orchestration::worker_sessions::tunnel;

pub(super) fn row() -> Value {
    let mut t = ssh::tests::entry(false);
    t["principal"] = json!("taomni_preview");
    t["classification"] = json!("public");
    t["ssh"].as_object_mut().unwrap().remove("expectedRevision");
    t["ssh"]["root"] = json!("/");
    t["ssh"]["health"] =
        json!({"protocol":"http-ready-v1","address":"127.0.0.1","port":48117,"ttlSecs":30});
    t
}

fn fixture() -> (Fixture, String) {
    ssh::CATALOG.set(Some(json!([row()]).to_string()));
    let f = Fixture::setup(row(), "synthetic-db-value");
    let s = f.owner.subscribe("main").unwrap();
    assert_eq!(s.settings["sshHealth"], true);
    (f, s.subscription_id)
}

fn command(f: &Fixture, action: Value) -> Result<Value> {
    f.remote_request(json!({"type":"tunnel","action":action}))
}

fn start(f: &Fixture, subscriber: &str) -> Value {
    let target = &f.remote_request(json!({"type":"list"})).unwrap()["targets"][0];
    let view = command(
        f,
        json!({"type":"tunnel.review","subscriber":subscriber,"route":{"mode":"direct"},
        "targetRef":target["targetRef"]}),
    )
    .unwrap();
    assert_eq!(view["tunnelOwner"], subscriber);
    assert_eq!(view["hostChanged"], false);
    assert_eq!(view["target"], *target);
    assert_eq!(view["target"]["ssh"], row()["ssh"]);
    redacted(&view);
    json!({"type":"tunnel.start","subscriber":subscriber,"review":view["review"],
        "targetRef":target["targetRef"],"bindAddr":"127.0.0.1","service":target["ssh"]["health"],
        "hostChanged":false,"confirmed":true})
}

fn activate(f: &Fixture, subscriber: &str) -> Arc<Operation> {
    let cmd = start(f, subscriber);
    let review = f.remote_cached(cmd["review"].as_str().unwrap());
    let mut result = None;
    let receipt = serde_json::from_value::<tunnel::Command>(cmd)
        .unwrap()
        .apply(
            &f.owner,
            review.access.clone(),
            |_, _| Err(denied()),
            |_| Ok(review),
            |op| result = Some(op),
        )
        .unwrap();
    let op = result.unwrap();
    assert_eq!(receipt["status"], "started");
    assert_eq!(receipt["operationId"], op.id);
    assert_eq!(receipt["service"], row()["ssh"]["health"]);
    assert_eq!(receipt["bindAddr"], "127.0.0.1");
    assert!(op.expires - now_ms() <= 30000);
    assert_eq!(receipt["subscriber"], subscriber);
    op
}

async fn exchange(f: &Fixture, subscriber: &str, op: &Operation) -> Projection {
    let grant = op.approval.tunnel().unwrap();
    let list = json!({"type":"tunnel.list","subscriber":subscriber});
    let read =
        json!({"type":"tunnel.read","subscriber":subscriber,"port":51238,"operationId":op.id});
    assert_eq!(
        command(f, list.clone()).unwrap()["items"][0]["state"],
        "starting"
    );
    assert!(command(f, read.clone()).is_err());
    let wait = grant.wait_for_read(51238);
    tokio::pin!(wait);
    tokio::select! {
        biased;
        _=&mut wait=>panic!("a listener requires the original owner"),
        _=tokio::task::yield_now()=>{}
    }
    let active = command(f, list.clone()).unwrap();
    assert_eq!(active["items"][0]["port"], 51238);
    assert_eq!(active["items"][0]["bindAddr"], "127.0.0.1");
    assert_eq!(active["items"][0]["state"], "listening");
    for (key, bad) in [
        ("port", json!(51239)),
        ("operationId", json!(Uuid::new_v4())),
        ("subscriber", json!("other")),
    ] {
        let mut wrong = read.clone();
        wrong[key] = bad;
        assert!(command(f, wrong).is_err());
    }
    assert_eq!(command(f, read.clone()).unwrap()["status"], "requested");
    wait.await.unwrap();
    assert!(command(f, read).is_err());
    assert_eq!(
        command(f, list.clone()).unwrap()["items"][0]["state"],
        "reading"
    );
    op.approval.current_tunnel().unwrap();
    let output = grant.complete(&op.approval, true).unwrap();
    assert!(grant.complete(&op.approval, false).is_err());
    assert_eq!(command(f, list).unwrap()["items"][0]["state"], "closed");
    output
}

fn claim(op: &Operation) -> Value {
    json!({"operationId":op.id,"action":TUNNEL_HEALTH})
}

#[test]
fn r861_accepts_only_the_public_pinned_account_and_fixed_loopback_http_service() {
    let parse = |item: Value| catalog::parse(&json!([item]).to_string());
    let approved = parse(row()).unwrap().remove(0);
    assert_eq!(approved.scope(), Scope::TunnelHealth);
    assert_eq!(approved.scope().command(), REMOTE);
    assert_eq!(approved.scope().destination(), "session:ssh-ready");
    assert_eq!(approved.preview()["classification"], "public");
    for (path, value) in [
        ("/environment", json!("production")),
        ("/classification", json!("internal")),
        ("/engine", json!("sftp")),
        ("/principal", json!("other")),
        ("/ssh/root", json!("/srv/taomni/git")),
        ("/ssh/health/address", json!("0.0.0.0")),
        ("/ssh/health/address", json!("localhost")),
        ("/ssh/health/port", json!(22)),
        ("/ssh/health/ttlSecs", json!(31)),
        ("/ssh/health/protocol", json!("socks")),
        ("/ssh/health", Value::Null),
        ("/ssh/hostKeySha256", json!("not-pinned")),
    ] {
        let mut changed = row();
        *changed.pointer_mut(path).unwrap() = value;
        assert!(parse(changed).is_err(), "{path}");
    }
    for key in [
        "fileName",
        "publicText",
        "publicRelease",
        "expectedRevision",
        "authenticator",
    ] {
        let mut bad = row();
        bad["ssh"][key] = json!("extra");
        assert!(parse(bad).is_err());
    }
    let mut alias = row();
    alias["id"] = json!("other");
    assert!(catalog::parse(&json!([alias, row()]).to_string()).is_err());
}

#[tokio::test]
async fn r861_main_subscriber_must_approve_the_original_service_and_normal_start_is_disjoint() {
    let (f, subscriber) = fixture();
    assert!(f.remote_review().is_err());
    assert!(
        !f.owner.subscribe("other").unwrap().settings["sshHealth"]
            .as_bool()
            .unwrap_or(false)
    );
    let preview = start(&f, &subscriber);
    assert!(
        f.remote_request(json!({"type":"start","review":preview["review"],"confirmed":true}))
            .is_err()
    );
    for (field, wrong) in [
        ("targetRef", json!("a".repeat(64))),
        ("subscriber", json!("wrong-owner")),
        ("confirmed", json!(false)),
        ("hostChanged", json!(true)),
        ("bindAddr", json!("0.0.0.0")),
    ] {
        let mut action = start(&f, &subscriber);
        action[field] = wrong;
        assert!(command(&f, action).is_err());
    }
    let mut changed = start(&f, &subscriber);
    changed["service"]["port"] = json!(48118);
    assert!(command(&f, changed).is_err());
    let mut extra = start(&f, &subscriber);
    extra["service"]["path"] = json!("/another");
    assert!(serde_json::from_value::<tunnel::Command>(extra).is_err());
    let revoked = start(&f, &subscriber);
    assert!(f.owner.unsubscribe(&subscriber));
    assert!(command(&f, revoked).is_err());
    assert!(
        f.owner
            .worker_sessions
            .find(f.dispatch())
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn r861_a_single_ready_flag_is_bound_to_one_original_operation_without_exposing_ports() {
    let (f, subscriber) = fixture();
    let op = activate(&f, &subscriber);
    let query = claim(&op);
    assert!(!f.invoke(query.clone()).ok);
    assert!(
        op.publish(op.sample_comparison(Scope::SshRevision, true))
            .is_err()
    );
    let data = exchange(&f, &subscriber, &op).await;
    op.publish(data).unwrap();
    assert!(
        !f.invoke(json!({"action":TUNNEL_HEALTH,"operationId":op.id,"port":51238}))
            .ok
    );
    let item = f
        .invoke(json!({"action":"session.get","operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(item["state"], "ready");
    assert!(item.get("port").is_none() && item.get("targetRef").is_none());
    let result = f.invoke(query.clone()).result.unwrap();
    assert_eq!(
        result,
        json!({"operationId":op.id,"action":TUNNEL_HEALTH,"ready":true})
    );
    assert!(!f.invoke(query).ok);
    let history = f.remote_request(json!({"type":"history"})).unwrap();
    assert_eq!(history["items"][0]["state"], "consumed");
    let item = history["items"][0].as_object().unwrap();
    assert_eq!(item.len(), 6);
    for key in [
        "operationId",
        "dispatchId",
        "state",
        "startedAtMs",
        "updatedAtMs",
        "expiresAtMs",
    ] {
        assert!(item.contains_key(key));
    }
    for phrase in [
        "taomni_preview",
        "/ready",
        "localhost",
        ":48117",
        "\"port\":",
        &subscriber,
    ] {
        assert!(!history.to_string().contains(phrase));
    }
}

#[tokio::test]
async fn r861_stopping_or_revoking_authority_never_exposes_a_late_readiness_reply() {
    for reason in ["stop", "lock", "identity", "receipt", "audit"] {
        let (f, subscriber) = fixture();
        let op = activate(&f, &subscriber);
        let result = exchange(&f, &subscriber, &op).await;
        match reason {
            "stop" => {
                let view = command(
                    &f,
                    json!({"type":"tunnel.stop","operationId":op.id,"subscriber":subscriber}),
                )
                .unwrap();
                assert_eq!(view["status"], "cancelling");
                assert!(op.stop.is_cancelled());
            }
            "lock" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "identity" => {
                assert!(f.owner.unsubscribe(&subscriber));
            }
            "receipt" => {
                f.owner.store_guard().unwrap().conn.execute("UPDATE worker_session_receipts SET state='cancelling' WHERE operation_id=?1",[&op.id]).unwrap();
            }
            _ => {
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute("DELETE FROM audit_log WHERE operation_id=?1", [&op.id])
                    .unwrap();
            }
        }
        assert!(op.approval.current_tunnel().is_err(), "{reason}");
        assert!(op.publish(result).is_err(), "{reason}");
        assert!(!f.invoke(claim(&op)).ok, "{reason}");
    }
}

#[tokio::test]
async fn r861_ready_tunnel_stops_only_by_original_identifier_and_never_inherits_another_window() {
    let (f, subscriber) = fixture();
    let op = activate(&f, &subscriber);
    op.publish(exchange(&f, &subscriber, &op).await).unwrap();
    for (who, id) in [
        (&subscriber, "another"),
        (&"wrong".to_owned(), op.id.as_str()),
    ] {
        assert!(
            command(
                &f,
                json!({"type":"tunnel.stop","subscriber":who,"operationId":id})
            )
            .is_err()
        );
    }
    assert!(!op.stop.is_cancelled());
    let stopped = command(
        &f,
        json!({"type":"tunnel.stop","subscriber":subscriber,"operationId":op.id}),
    )
    .unwrap();
    assert_eq!(stopped["status"], "revoked");
    assert!(op.stop.is_cancelled());
    assert!(!f.invoke(claim(&op)).ok);
    assert_eq!(
        f.remote_request(json!({"type":"history"})).unwrap()["items"][0]["state"],
        "revoked"
    );
}

#[tokio::test]
async fn r861_restart_retires_each_tunnel_and_its_original_audit_together() {
    for (phase, expected) in [
        ("reading", "interrupted"),
        ("cancelling", "interrupted"),
        ("ready", "revoked"),
        ("consumed", "consumed"),
    ] {
        let (f, subscriber) = fixture();
        let op = activate(&f, &subscriber);
        if phase == "cancelling" {
            command(
                &f,
                json!({"type":"tunnel.stop","subscriber":subscriber,"operationId":op.id}),
            )
            .unwrap();
        } else if matches!(phase, "ready" | "consumed") {
            op.publish(exchange(&f, &subscriber, &op).await).unwrap();
            if phase == "consumed" {
                assert!(f.invoke(claim(&op)).ok);
            }
        }
        {
            let store = f.owner.store_guard().unwrap();
            let pair = || -> (String, String) {
                store.conn.query_row(
                    "SELECT r.state,a.result FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
                     WHERE r.operation_id=?1 AND a.policy=?2 AND r.action=?3 AND a.actor='desktop:main'",
                    rusqlite::params![op.id,Scope::TunnelHealth.policy(),TUNNEL_HEALTH],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                ).unwrap()
            };
            assert_eq!(pair(), (phase.to_owned(), phase.to_owned()));
            for _ in 0..2 {
                crate::orchestration::worker_sessions::receipts::recover(&store.conn, now_ms())
                    .unwrap();
                assert_eq!(pair(), (expected.to_owned(), expected.to_owned()));
            }
        }
        assert!(!f.invoke(claim(&op)).ok);
    }
}
