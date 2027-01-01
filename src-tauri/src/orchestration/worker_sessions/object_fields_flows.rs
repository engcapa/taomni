use super::*;
use sha2::{Digest, Sha256};

const PAYLOAD: &[u8] = br#"{"ready":true,"unrelated":"not_disclosed","available_units":-2407}"#;

fn selected(provider: &str) -> Value {
    let mut row = objects::tests::entry(provider, true);
    row["object"]["fields"] = json!([
        {"name":"available_units","kind":"integer"},
        {"name":"ready","kind":"boolean"}
    ]);
    row["object"]["verify"] =
        json!({"bytes":PAYLOAD.len(),"sha256":hex::encode(Sha256::digest(PAYLOAD))});
    row
}

pub(super) fn fixture(provider: &str) -> Fixture {
    let row = selected(provider);
    objects::CATALOG.set(Some(json!([row]).to_string()));
    Fixture::setup(row, "synthetic-db-value")
}

pub(super) fn output(op: &Operation) -> Projection {
    let t = &op.approval.remote().unwrap().source.target;
    objects::sample(t, &op.approval.token, PAYLOAD)
}

fn request(op: &Operation) -> Value {
    json!({"action":OBJECT_FIELDS,"operationId":op.id})
}

#[tokio::test]
async fn r591_verified_fields_need_the_exact_review_and_one_current_worker_claim() {
    for provider in ["aws", "minio", "azure"] {
        let f = fixture(provider);
        assert!(single_plan("Codex", &[OBJECT_FIELDS.into()]).unwrap());
        for other in [OBJECT_LIST, OBJECT_SIZE, OBJECT_VERIFY] {
            assert!(single_plan("Codex", &[OBJECT_FIELDS.into(), other.into()]).is_err());
            assert!(!configured(other));
        }
        assert!(configured(OBJECT_FIELDS));
        let listed = f.storage_request(json!({"type":"list"})).unwrap();
        assert_eq!(listed["targets"].as_array().unwrap().len(), 1);
        let review = f.storage_review().unwrap();
        redacted(&review);
        assert_eq!(review["target"]["object"], selected(provider)["object"]);
        let op = f.storage_operation();
        let t = &op.approval.remote().unwrap().source.target;
        assert!(
            op.publish(op.sample_storage(Observation::Size(21)))
                .is_err()
        );
        assert!(
            op.publish(op.sample_storage(Observation::Matches(true)))
                .is_err()
        );
        assert!(
            op.publish(objects::sample(t, "other-review", PAYLOAD))
                .is_err()
        );
        op.publish(output(&op)).unwrap();
        let status = f
            .invoke(json!({"action":"session.get","operationId":op.id}))
            .result
            .unwrap();
        assert_eq!(status["action"], OBJECT_FIELDS);
        assert!(!status.to_string().contains("available_units"));
        for other in [
            OBJECT_VERIFY,
            OBJECT_LIST,
            OBJECT_SIZE,
            "storage.get",
            "storage.list_objects",
            SFTP_VERIFY,
        ] {
            assert!(!f.invoke(json!({"action":other,"operationId":op.id})).ok);
        }
        for key in [
            "key",
            "bucket",
            "prefix",
            "fields",
            "columns",
            "targetRef",
            "url",
            "credentials",
            "payload",
        ] {
            let mut bad = request(&op);
            bad[key] = json!("other");
            assert!(!f.invoke(bad).ok);
        }
        let reply = f.invoke(request(&op)).result.unwrap();
        assert_eq!(
            reply,
            json!({"operationId":op.id,"action":OBJECT_FIELDS,
            "fields":[{"name":"available_units","value":-2407},{"name":"ready","value":true}]})
        );
        assert!(!f.invoke(request(&op)).ok);
        assert!(op.data.lock().unwrap().is_none());
        let history = f.storage_request(json!({"type":"history"})).unwrap();
        assert_eq!(history["items"][0]["state"], "consumed");
        assert_eq!(f.history(), json!([]));
        redacted(&history);
        for marker in [
            "-2407",
            "not_disclosed",
            "available_units",
            "approved/",
            "Q1.json",
            "sha256",
        ] {
            assert!(!history.to_string().contains(marker));
        }
    }
}

#[tokio::test]
async fn r591_late_cancelled_replaced_or_relocked_object_answers_cannot_be_used() {
    let f = fixture("azure");
    let op = f.storage_operation();
    let mut changed = selected("azure");
    changed["object"]["fields"][0]["name"] = json!("other");
    objects::CATALOG.set(Some(json!([changed]).to_string()));
    assert!(op.publish(output(&op)).is_err());
    op.finish("revoked");
    objects::CATALOG.set(Some(json!([selected("azure")]).to_string()));
    let pending = f.storage_operation();
    let cancelled = f
        .storage_request(json!({"type":"cancel","operationId":pending.id}))
        .unwrap();
    assert_eq!(cancelled["status"], "cancelling");
    assert!(pending.stop.is_cancelled());
    assert!(pending.publish(output(&pending)).is_err());
    pending.finish("unconfirmed");
    let current = f.storage_operation();
    current.publish(output(&current)).unwrap();
    f.vault.update(CREDENTIAL, "replacement").unwrap();
    assert!(!f.invoke(request(&current)).ok);
    current.finish("revoked");
    let ready = f.storage_operation();
    ready.publish(output(&ready)).unwrap();
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(ready.stop.is_cancelled());
    assert!(ready.data.lock().unwrap().is_none());
    assert!(!f.invoke(request(&ready)).ok);
}

#[tokio::test]
async fn r591_restoring_or_reopening_clears_the_live_field_projection_and_retires_its_audit() {
    for published in [false, true] {
        let f = fixture("minio");
        let op = f.storage_operation();
        if published {
            op.publish(output(&op)).unwrap();
        }
        let path = f.temp.path().join("snapshot.db");
        f.owner
            .store_guard()
            .unwrap()
            .backup_to_path(&path)
            .unwrap();
        let archived = Connection::open(&path).unwrap();
        {
            let s = f.owner.store_guard().unwrap();
            recover(&s.conn, now_ms()).unwrap();
            for db in [&archived, &s.conn] {
                let (state,policy,result):(String,String,String)=db.query_row(
                    "SELECT state,policy,result FROM worker_session_receipts JOIN audit_log USING(operation_id) WHERE operation_id=?1",
                    [&op.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
                assert_eq!(state, if published { "revoked" } else { "interrupted" });
                assert_eq!(state, result);
                assert_eq!(policy, "worker.session.object.fields.v1");
            }
        }
        assert!(!f.invoke(request(&op)).ok);
    }
}

#[tokio::test]
async fn r591_verifying_the_same_bytes_does_not_authorize_a_field_read_or_expose_its_target() {
    let row = selected("aws");
    let mut other = row.clone();
    other["id"] = json!("only_verify");
    other["object"].as_object_mut().unwrap().remove("fields");
    objects::CATALOG.set(Some(json!([row, other]).to_string()));
    let f = Fixture::setup(other, "synthetic-db-value");
    let listed = f.storage_request(json!({"type":"list"})).unwrap();
    assert_eq!(listed["targets"].as_array().unwrap().len(), 1);
    assert_eq!(listed["targets"][0]["id"], "only_verify");
    assert!(listed["targets"][0]["object"].get("fields").is_none());
    let hidden = catalog::for_endpoint(STORAGE)
        .unwrap()
        .into_iter()
        .find(|v| v.scope() == Scope::ObjectFields)
        .unwrap();
    assert!(
        f.storage_request(
            json!({"type":"review","targetRef":hidden.digest(),"route":{"mode":"direct"}})
        )
        .is_err()
    );
    let op = f.storage_operation();
    assert!(
        op.publish(objects::sample(&hidden, &op.approval.token, PAYLOAD))
            .is_err()
    );
    op.publish(op.sample_storage(Observation::Matches(true)))
        .unwrap();
    assert!(!f.invoke(request(&op)).ok);
    let reply = f
        .invoke(json!({"action":OBJECT_VERIFY,"operationId":op.id}))
        .result
        .unwrap();
    assert_eq!(
        reply,
        json!({"action":OBJECT_VERIFY,"operationId":op.id,"matches":true})
    );
}
