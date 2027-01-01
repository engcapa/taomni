//! Exercise the real storage review manager and main/Worker lease gates.
//! The synthetic body never enters a service, browser or process boundary.
use super::*;
use sha2::{Digest, Sha256};

const BODY: &[u8] = br#"{"release":{"metrics":{"units":42},"status":{"stable":true}}}"#;
const VERSION: &str = "3e1a1061-fa62-45c5-a1c3-6706499cdd70";
fn row(provider: &str) -> Value {
    let mut entry = objects::tests::entry(provider, true);
    entry["classification"] = json!("public");
    entry["object"]["verify"] =
        json!({"bytes":BODY.len(),"sha256":hex::encode(Sha256::digest(BODY))});
    let (version, etag) = if provider == "azure" {
        ("2026-04-07T19:20:21.1234567Z", "0x8DA76B16217994C")
    } else {
        (VERSION, "8d1f69fa6cc8743728f378766ee9ebaf")
    };
    entry["object"]["paths"] = json!({"versionId":version,"etag":format!("\"{etag}\""),
        "select":[{"name":"count","segments":["release","metrics","units"],"kind":"integer"},
          {"name":"ready","segments":["release","status","stable"],"kind":"boolean"}]});
    entry
}
fn setup(provider: &str) -> Fixture {
    let entry = row(provider);
    objects::CATALOG.set(Some(json!([entry]).to_string()));
    Fixture::setup(entry, "synthetic-db-value")
}
fn review(f: &Fixture) -> Value {
    let subscriber = f.owner.subscribe("main").unwrap().subscription_id;
    let targets = f.storage_request(json!({"type":"list"})).unwrap();
    let item = &targets["targets"][0];
    let picked = f
        .storage_request(json!({"type":"review","targetRef":item["targetRef"],
        "route":{"mode":"direct"},"pathsOwner":subscriber}))
        .unwrap();
    assert_eq!(&picked["target"], item);
    assert_eq!(picked["pathsOwner"], subscriber);
    redacted(&picked);
    picked
}
pub(super) fn consent(picked: &Value) -> Value {
    let object = &picked["target"]["object"];
    json!({"confirmed":true,"publicScalarsOnly":true,"fixedVersion":true,
        "pathsOwner":picked["pathsOwner"],"targetRef":picked["target"]["targetRef"],
        "verify":object["verify"],"paths":object["paths"],"approvedNames":["count","ready"]})
}
fn operation(f: &Fixture) -> Arc<Operation> {
    let picked = review(f);
    let approval = f
        .owner
        .worker_sessions
        .take_for(
            f.dispatch(),
            &f.task,
            picked["review"].as_str().unwrap(),
            f.owner.vault_epoch(),
            STORAGE,
        )
        .unwrap();
    let decision = serde_json::from_value(consent(&picked)).unwrap();
    let ack = objects::paths::confirm(&f.owner, &approval, Some(&decision)).unwrap();
    assert_eq!(ack.as_deref(), picked["target"]["targetRef"].as_str());
    assert!(objects::paths::confirm(&f.owner, &approval, Some(&decision)).is_err());
    let op = Operation::new(approval).unwrap();
    op.start(&f.owner).unwrap();
    op
}
fn sample(op: &Operation) -> Projection {
    let t = &op.approval.remote().unwrap().source.target;
    objects::paths::sample(t, &op.approval.token, &op.id, BODY).unwrap()
}
fn claim(op: &Operation) -> Value {
    json!({"operationId":op.id,"action":OBJECT_PATHS})
}

#[tokio::test]
async fn r1156_object_paths_only_main_can_review_a_separately_granted_version() {
    let f = setup("minio");
    let main = f.owner.subscribe("main").unwrap();
    assert_eq!(main.settings["objectPaths"], true);
    assert_ne!(main.settings["objectFields"], true);
    assert_ne!(
        f.owner.subscribe("detached").unwrap().settings["objectPaths"],
        true
    );
    assert!(
        execute_storage(
            f.owner.clone(),
            "detached",
            f.request(json!({"type":"list"}))
        )
        .await
        .is_err()
    );
    assert!(f.storage_review().is_err());
    assert!(single_plan("Codex", &[OBJECT_PATHS.to_owned()]).unwrap());
    assert!(configured(OBJECT_PATHS));
    for other in [
        OBJECT_FIELDS,
        OBJECT_LIST,
        OBJECT_SIZE,
        OBJECT_VERIFY,
        HBASE_FLAGS,
    ] {
        assert!(single_plan("Codex", &[OBJECT_PATHS.into(), other.into()]).is_err());
    }
    let items = f.storage_request(json!({"type":"list"})).unwrap();
    let mut pick = json!({"type":"review","route":{"mode":"settings"},"targetRef":items["targets"][0]["targetRef"]});
    pick["flagsOwner"] = json!(main.subscription_id);
    assert!(f.storage_request(pick.clone()).is_err());
    pick["pathsOwner"] = json!(main.subscription_id);
    assert!(f.storage_request(pick.clone()).is_err());
    pick.as_object_mut().unwrap().remove("flagsOwner");
    assert!(f.command(pick).is_err());
    let r = review(&f);
    f.storage_request(json!({"type":"dismiss","review":r["review"]}))
        .unwrap();
    assert!(f.storage_request(json!({"type":"start","review":r["review"],"confirmed":true,"acknowledgePaths":consent(&r)})).is_err());
}

#[tokio::test]
async fn r1156_object_paths_reject_mixed_owner_revision_and_partial_leaf_consent() {
    let f = setup("minio");
    for reason in [
        "omitted",
        "confirmed",
        "fixedVersion",
        "publicScalarsOnly",
        "pathsOwner",
        "targetRef",
        "verify",
        "versionId",
        "etag",
        "partial",
        "order",
        "duplicates",
        "path",
        "name",
        "type",
        "unsubscribe",
    ] {
        let r = review(&f);
        let mut ack = consent(&r);
        match reason {
            "omitted" => (),
            "pathsOwner" => ack[reason] = json!("foreign"),
            "targetRef" => ack[reason] = json!("a".repeat(64)),
            "verify" => ack["verify"]["bytes"] = json!(2048),
            "versionId" => ack["paths"][reason] = json!(Uuid::new_v4().to_string()),
            "etag" => ack["paths"][reason] = json!(format!("\"{}\"", "a".repeat(32))),
            "partial" => ack["approvedNames"] = json!(["count"]),
            "order" => ack["approvedNames"] = json!(["ready", "count"]),
            "duplicates" => ack["approvedNames"] = json!(["ready", "ready"]),
            "path" => ack["paths"]["select"][1]["segments"][1] = json!("replacement"),
            "name" => ack["paths"]["select"][1]["name"] = json!("renamed"),
            "type" => ack["paths"]["select"][1]["kind"] = json!("integer"),
            "unsubscribe" => assert!(f.owner.unsubscribe(r["pathsOwner"].as_str().unwrap())),
            key => ack[key] = json!(false),
        }
        let mut start = json!({"type":"start","confirmed":true,"review":r["review"]});
        if reason != "omitted" {
            start["acknowledgePaths"] = ack;
        }
        assert!(f.storage_request(start.clone()).is_err(), "{reason}");
        assert!(f.storage_request(start).is_err());
        assert!(
            f.storage_request(json!({"type":"history"})).unwrap()["items"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
}

#[tokio::test]
async fn r1156_object_paths_one_original_operation_releases_only_public_aliases() {
    for provider in ["minio", "azure", "aws"] {
        let f = setup(provider);
        let op = operation(&f);
        let t = &op.approval.remote().unwrap().source.target;
        assert!(
            op.publish(op.sample_storage(Observation::Matches(true)))
                .is_err()
        );
        assert!(
            op.publish(objects::paths::sample(t, "other-review", &op.id, BODY).unwrap())
                .is_err()
        );
        assert!(
            op.publish(objects::paths::sample(t, &op.approval.token, "foreign", BODY).unwrap())
                .is_err()
        );
        op.publish(sample(&op)).unwrap();
        assert!(op.publish(sample(&op)).is_err());
        let status = f
            .invoke(json!({"action":"session.get","operationId":op.id}))
            .result
            .unwrap();
        assert_eq!(status["action"], OBJECT_PATHS);
        for action in [
            OBJECT_FIELDS,
            OBJECT_LIST,
            OBJECT_SIZE,
            OBJECT_VERIFY,
            "storage.get",
            "storage.download",
        ] {
            assert!(!f.invoke(json!({"action":action,"operationId":op.id})).ok);
        }
        for key in [
            "key",
            "path",
            "paths",
            "versionId",
            "etag",
            "fields",
            "auth",
            "uri",
            "targetRef",
            "selector",
        ] {
            let mut wrong = claim(&op);
            wrong[key] = json!("override");
            assert!(!f.invoke(wrong).ok);
        }
        let values = f.invoke(claim(&op)).result.unwrap();
        assert_eq!(
            values,
            json!({"operationId":op.id,"action":OBJECT_PATHS,"fields":[
            {"name":"count","value":42},{"name":"ready","value":true}]})
        );
        assert!(!f.invoke(claim(&op)).ok);
        let history = f.storage_request(json!({"type":"history"})).unwrap();
        assert_eq!(history["items"][0]["state"], "consumed");
        assert_eq!(f.history(), json!([]));
        for value in [status, values, history] {
            redacted(&value);
            for hidden in [
                "approved/",
                "Q1.json",
                "release",
                "metrics",
                "units",
                "stable",
                "etag",
                "versionId",
                "pathsOwner",
                "segments",
                VERSION,
            ] {
                assert!(!value.to_string().contains(hidden));
            }
        }
    }
}

#[tokio::test]
async fn r1156_object_paths_lock_revoke_pending_and_withdraw_ready_without_retry() {
    let f = setup("aws");
    let first = operation(&f);
    let stop = json!({"type":"cancel","operationId":first.id});
    assert_eq!(f.storage_request(stop).unwrap()["status"], "cancelling");
    assert!(first.stop.is_cancelled());
    let current = || f.owner.worker_sessions.find(f.dispatch()).unwrap();
    assert!(Arc::ptr_eq(&first, &current().unwrap()));
    assert!(first.publish(sample(&first)).is_err());
    first.finish("unconfirmed");
    assert!(current().is_none());
    let next = operation(&f);
    next.publish(sample(&next)).unwrap();
    let cancel = json!({"type":"cancel","operationId":next.id});
    assert_eq!(
        f.storage_request(cancel.clone()).unwrap()["status"],
        "revoked"
    );
    assert!(!f.invoke(claim(&next)).ok);
    assert!(f.storage_request(cancel).is_err());
    assert!(current().is_none());
    let locked = operation(&f);
    next.finish("revoked");
    assert!(Arc::ptr_eq(&locked, &current().unwrap()));
    assert!(!locked.stop.is_cancelled());
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(locked.publish(sample(&locked)).is_err());
    assert!(!f.invoke(claim(&locked)).ok);
}

#[tokio::test]
async fn r1156_object_paths_recheck_source_lease_digest_and_persistent_approval_before_pickup() {
    for reason in [
        "session", "lease", "version", "tag", "name", "path", "digest", "vault", "audit", "receipt",
    ] {
        let f = setup("minio");
        let op = operation(&f);
        op.publish(sample(&op)).unwrap();
        match reason{
            "session"=>f.db.execute_batch("UPDATE sessions SET session_type='PostgreSQL';UPDATE sessions SET session_type='S3'").unwrap(),
            "lease"=>{
                let l=&f.lease;
                f.owner.leases.issue(l.principal.clone(),l.role,"g",f.owner.instance_id(),
                    l.run_id.clone(),l.dispatch_id.clone(),l.epoch,"cli",now_ms()).unwrap();
            }
            "vault"=>{f.owner.on_vault_locked(now_ms()).unwrap();}
            "audit"=>{f.owner.store_guard().unwrap().conn.execute(
                "UPDATE audit_log SET policy='worker.session.object.fields.v1' WHERE operation_id=?1",[&op.id]).unwrap();}
            "receipt"=>f.damage_ready_target(&op),
            _=>{
                let mut changed=row("minio");
                let object=&mut changed["object"];
                match reason{
                    "version"=>object["paths"]["versionId"]=json!(Uuid::new_v4().to_string()),
                    "tag"=>object["paths"]["etag"]=json!(format!("\"{}\"", "2".repeat(32))),
                    "name"=>object["paths"]["select"][0]["name"]=json!("build_count"),
                    "path"=>object["paths"]["select"][0]["segments"][2]=json!("count"),
                    "digest"=>object["verify"]["sha256"]=json!("b".repeat(64)),
                    _=>unreachable!(),
                }
                objects::CATALOG.set(Some(json!([changed]).to_string()));
            }
        }
        assert!(op.ensure_current().is_err(), "{reason}");
        assert!(!f.invoke(claim(&op)).ok, "{reason}");
    }

    // An unrelated main subscriber may coexist. It must never inherit
    // the original subscriber's approval, even after successful publication.
    for ready in [false, true] {
        let f = setup("minio");
        let op = operation(&f);
        let subscriber = op
            .approval
            .remote()
            .unwrap()
            .selection_grant
            .as_ref()
            .unwrap()
            .subscriber()
            .to_owned();
        if ready {
            op.publish(sample(&op)).unwrap();
        }
        let replacement = f.owner.subscribe("main").unwrap();
        assert_ne!(subscriber, replacement.subscription_id);
        op.ensure_current().unwrap();
        let status = json!({"action":"session.get","operationId":op.id});
        if ready {
            let first = f.invoke(status.clone()).result.unwrap();
            assert_eq!(first["action"], OBJECT_PATHS);
            assert_eq!(
                f.storage_request(json!({"type":"history"})).unwrap()["items"][0]["state"],
                "ready"
            );
        }
        assert!(f.owner.unsubscribe_window(&subscriber, "main"));
        assert!(op.ensure_current().is_err());
        if !ready {
            assert!(op.publish(sample(&op)).is_err());
        }
        assert!(!f.invoke(status).ok);
        assert!(!f.invoke(claim(&op)).ok);
        assert!(!f.invoke(claim(&op)).ok);
    }
}

#[tokio::test]
async fn r1156_object_paths_restart_and_backup_keep_audit_without_resumable_content() {
    for published in [false, true] {
        let f = setup("azure");
        let op = operation(&f);
        if published {
            op.publish(sample(&op)).unwrap();
        }
        let path = f.temp.path().join("archive.db");
        f.owner
            .store_guard()
            .unwrap()
            .backup_to_path(&path)
            .unwrap();
        let archive = Connection::open(&path).unwrap();
        {
            let store = f.owner.store_guard().unwrap();
            recover(&store.conn, now_ms()).unwrap();
            for db in [&archive, &store.conn] {
                let(state,policy,result):(String,String,String)=db.query_row(
                    "SELECT state,policy,result FROM worker_session_receipts JOIN audit_log USING(operation_id) WHERE operation_id=?1",
                    [&op.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
                assert_eq!(state, if published { "revoked" } else { "interrupted" });
                assert_eq!(state, result);
                assert_eq!(policy, "worker.session.object.paths.v1");
            }
        }
        assert!(op.ensure_current().is_err());
        assert!(!f.invoke(claim(&op)).ok);
    }
}

#[test]
fn r1156_object_paths_refuse_duplicate_profiles_and_shared_account_fallback() {
    let fixed = row("aws");
    for reason in ["session", "credential", "host", "new bucket"] {
        let mut second = objects::tests::entry("aws", true);
        second["id"] = json!("another");
        if reason != "session" {
            second["sessionId"] = json!(Uuid::new_v4().to_string());
        }
        if reason != "credential" {
            second["credentialId"] = json!(Uuid::new_v4().to_string());
        }
        if reason == "new bucket" {
            second["object"]["bucket"] = json!("releases");
            second["host"] = json!("releases.s3.us-east-1.amazonaws.com");
        }
        if reason == "session" || reason == "credential" {
            second["principal"] = json!("AKIA1111111111111111");
        }
        assert!(catalog::parse(&json!([second]).to_string()).is_ok());
        assert!(
            catalog::parse(&json!([fixed, second]).to_string()).is_err(),
            "{reason}"
        );
    }
}

#[path = "object_paths_hosted.rs"]
mod hosted;
