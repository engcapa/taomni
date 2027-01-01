use super::*;
use objects::inspection::{Observation, reading_id};

pub(super) fn options(row: &Value) -> Value {
    let reference = format!("vault:{CREDENTIAL}");
    let provider = &row["object"]["provider"];
    let mut options = if provider == "azure" {
        json!({"provider":provider,"accountName":row["principal"],"azureAuth":"bearer",
            "azureBearerToken":reference,"defaultContainer":row["object"]["bucket"],"endpointSuffix":"core.windows.net"})
    } else {
        let mut o = json!({"provider":provider,"region":row["object"]["region"],"awsAuth":"keys",
            "accessKeyId":row["principal"],"secretAccessKey":reference,"pathStyle":provider=="minio",
            "defaultBucket":row["object"]["bucket"]});
        if provider == "minio" {
            let host = row["host"].as_str().unwrap();
            let mut endpoint = format!("https://{host}");
            if row["port"] != 443 {
                endpoint += &format!(":{}", row["port"])
            }
            o["endpoint"] = json!(endpoint);
        }
        o
    };
    options["networkSettings"] = json!({"proxyKind":"none","localForwards":[],"jumpSessionId":""});
    options
}

impl Fixture {
    fn storage_request(&self, cmd: Value) -> Result<Value> {
        self.request(cmd)
            .apply_for(&self.owner, self.owner.vault_epoch(), STORAGE)
    }

    fn storage_review(&self) -> Result<Value> {
        let targets = self.storage_request(json!({"type":"list"}))?;
        let target = &targets["targets"][0];
        self.storage_request(
            json!({"type":"review","targetRef":target["targetRef"],"route":{"mode":"direct"}}),
        )
    }

    fn storage_operation(&self) -> Arc<Operation> {
        let review = self.storage_review().unwrap();
        let approval = self
            .owner
            .worker_sessions
            .take_for(
                self.dispatch(),
                &self.task,
                review["review"].as_str().unwrap(),
                self.owner.vault_epoch(),
                STORAGE,
            )
            .unwrap();
        let operation = Operation::new(approval).unwrap();
        operation.start(&self.owner).unwrap();
        operation
    }
}

fn provision(provider: &str, verify: bool) -> Fixture {
    let target = objects::tests::entry(provider, verify);
    objects::CATALOG.set(Some(json!([target]).to_string()));
    Fixture::setup(target, "synthetic-db-value")
}

#[tokio::test]
async fn r198_exact_object_ticket_cannot_be_used_for_a_second_operation_or_another_scope() {
    for (provider, verify) in [("aws", false), ("minio", true), ("azure", true)] {
        let f = provision(provider, verify);
        for endpoint in [COMMAND, REMOTE, workspace::COMMAND] {
            assert!(
                f.request(json!({"type":"list"}))
                    .apply_for(&f.owner, f.owner.vault_epoch(), endpoint)
                    .is_err()
            );
        }
        let review = f.storage_review().unwrap();
        redacted(&review);
        assert_eq!(review["target"]["object"]["provider"], provider);
        assert!(review["target"].get("principal").is_none());
        assert_eq!(review["target"]["object"]["key"], "approved/Q1.json");
        let op = f.storage_operation();
        assert_eq!(
            op.approval
                .remote()
                .unwrap()
                .source
                .credential()
                .unwrap()
                .as_str(),
            "synthetic-db-value"
        );
        assert!(
            op.publish(op.sample_comparison(Scope::SftpVerify, true))
                .is_err()
        );
        if verify {
            assert!(op.publish(op.sample_storage(Observation::Size(4))).is_err());
            op.publish(op.sample_storage(Observation::Matches(true)))
                .unwrap();
        } else {
            assert!(
                op.publish(op.sample_storage(Observation::Size(objects::MAX_SIZE + 1)))
                    .is_err()
            );
            op.publish(op.sample_storage(Observation::Size(4))).unwrap();
        }
        let (action, other) = if verify {
            (OBJECT_VERIFY, OBJECT_SIZE)
        } else {
            (OBJECT_SIZE, OBJECT_VERIFY)
        };
        let read = json!({"action":action,"operationId":op.id});
        for forbidden in [
            json!({"action":other,"operationId":op.id}),
            json!({"action":action,"operationId":op.id,"key":"other"}),
            json!({"action":action,"operationId":op.id,"url":"other"}),
            json!({"action":SFTP_VERIFY,"operationId":op.id}),
        ] {
            assert!(!f.invoke(forbidden).ok);
        }
        let body = f.invoke(read.clone()).result.unwrap();
        if verify {
            assert_eq!(
                body,
                json!({"action":action,"operationId":op.id,"matches":true})
            );
        } else {
            assert_eq!(body, json!({"action":action,"operationId":op.id,"bytes":4}));
        }
        assert!(!f.invoke(read).ok);
        let records = f.storage_request(json!({"type":"history"})).unwrap();
        assert_eq!(records["items"][0]["state"], "consumed");
        redacted(&records);
        assert!(!records.to_string().contains("approved/"));
        assert_eq!(f.history(), json!([]));
        let store = f.owner.store_guard().unwrap();
        assert!(matches!(
            route::Choice::saved_for(&store, STORAGE).unwrap(),
            route::Choice::Direct {}
        ));
        assert!(matches!(
            route::Choice::saved_for(&store, REMOTE).unwrap(),
            route::Choice::Settings {}
        ));
    }
}

#[tokio::test]
async fn r198_storage_does_not_fall_back_to_another_secret_profile_or_route() {
    for provider in ["aws", "minio", "azure"] {
        let f = provision(provider, true);
        let row = objects::tests::entry(provider, true);
        for (field, value) in [
            ("endpoint", json!("https://unrelated.invalid")),
            ("awsAuth", json!("profile")),
            ("secretAccessKey", json!("plaintext")),
            ("networkSettings", json!({"proxyKind":"http"})),
            ("connectionString", json!("another")),
            ("sessionToken", json!("unexpected")),
            ("azureBearerToken", json!("vault:wrong")),
            ("passwordRef", json!("vault:wrong")),
        ] {
            let mut changed = options(&row);
            changed[field] = value;
            f.db.execute("UPDATE sessions SET options_json=?1", [changed.to_string()])
                .unwrap();
            assert!(f.storage_review().is_err(), "{provider} {field}");
        }
        f.db.execute(
            "UPDATE sessions SET options_json=?1",
            [options(&row).to_string()],
        )
        .unwrap();
        let op = f.storage_operation();
        op.publish(op.sample_storage(Observation::Matches(true)))
            .unwrap();
        f.vault.update(CREDENTIAL, "synthetic-db-value").unwrap();
        assert!(
            !f.invoke(json!({"action":OBJECT_VERIFY,"operationId":op.id}))
                .ok
        );
        op.finish("revoked");
        let next = f.storage_operation();
        let answer = f
            .storage_request(json!({"type":"cancel","operationId":next.id}))
            .unwrap();
        assert_eq!(answer["status"], "cancelling");
        assert!(next.stop.is_cancelled());
        assert!(
            next.publish(next.sample_storage(Observation::Matches(true)))
                .is_err()
        );
        next.finish("cancelled");
        assert!(
            f.storage_request(json!({"type":"history"})).unwrap()["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["state"] == "cancelled")
        );
    }
}

#[tokio::test]
async fn r235_prefix_grant_is_separate_consumable_once_and_revoked_on_credential_or_catalog_change()
{
    for provider in ["aws", "minio", "azure"] {
        let row = objects::tests::list_entry(provider);
        let set = |value: &Value| objects::CATALOG.set(Some(json!([value]).to_string()));
        set(&row);
        let f = Fixture::setup(row.clone(), "synthetic-db-value");
        assert!(f.command(json!({"type":"list"})).is_err());
        let review = f.storage_review().unwrap();
        assert_eq!(review["target"]["object"]["list"], row["object"]["list"]);
        assert!(review["target"]["object"].get("key").is_none());
        redacted(&review);
        let mut changed = row.clone();
        changed["object"]["list"]["maxKeys"] = json!(12);
        let pending = f
            .owner
            .worker_sessions
            .take_for(
                f.dispatch(),
                &f.task,
                review["review"].as_str().unwrap(),
                f.owner.vault_epoch(),
                STORAGE,
            )
            .unwrap();
        set(&changed);
        assert!(Operation::new(pending).unwrap().start(&f.owner).is_err());
        set(&row);
        let op = f.storage_operation();
        assert!(
            op.publish(op.sample_storage(Observation::Matches(true)))
                .is_err()
        );
        assert!(
            op.publish(op.sample_storage(Observation::Size(99)))
                .is_err()
        );
        op.publish(op.sample_storage(objects::tests::listing_sample()))
            .unwrap();
        let read = json!({"action":OBJECT_LIST,"operationId":op.id});
        for forbidden in [
            json!({"action":OBJECT_VERIFY,"operationId":op.id}),
            json!({"action":OBJECT_SIZE,"operationId":op.id}),
            json!({"action":OBJECT_LIST,"operationId":op.id,"prefix":"other/"}),
            json!({"action":OBJECT_LIST,"operationId":op.id,"marker":"cursor"}),
            json!({"action":OBJECT_LIST,"operationId":op.id,"maxKeys":11}),
            json!({"action":OBJECT_LIST,"operationId":op.id,"url":"https://other"}),
        ] {
            assert!(!f.invoke(forbidden).ok);
        }
        let listing = f.invoke(json!({"action":"session.list"})).result.unwrap();
        assert_eq!(listing["items"][0]["action"], OBJECT_LIST);
        assert!(!listing.to_string().contains("file.json"));
        let result = f.invoke(read.clone()).result.unwrap();
        assert_eq!(
            result,
            json!({"action":OBJECT_LIST,"operationId":op.id,"items":[{"name":"file.json","bytes":42}],"pages":1,"hasMore":false})
        );
        assert!(!f.invoke(read).ok);
        let history = f.storage_request(json!({"type":"history"})).unwrap();
        assert_eq!(history["items"][0]["state"], "consumed");
        let saved: String = f
            .owner
            .store_guard()
            .unwrap()
            .conn
            .query_row(
                "SELECT action FROM worker_session_receipts WHERE operation_id=?1",
                [&op.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(saved, OBJECT_LIST);
        assert!(history["items"][0].get("action").is_none());
        redacted(&history);
        for text in ["approved/", "file.json", "reports", "marker"] {
            assert!(!history.to_string().contains(text));
        }
        let op = f.storage_operation();
        op.publish(op.sample_storage(objects::tests::listing_sample()))
            .unwrap();
        f.vault.update(CREDENTIAL, "synthetic-db-value").unwrap();
        assert!(
            !f.invoke(json!({"action":OBJECT_LIST,"operationId":op.id}))
                .ok
        );
        op.finish("revoked");
        let op = f.storage_operation();
        let stopped = f
            .storage_request(json!({"type":"cancel","operationId":op.id}))
            .unwrap();
        assert_eq!(stopped["status"], "cancelling");
        assert!(op.stop.is_cancelled());
        assert!(
            op.publish(op.sample_storage(objects::tests::listing_sample()))
                .is_err()
        );
        op.finish("cancelled");
    }
}

#[path = "object_fields_flows.rs"]
mod fields;
#[path = "object_paths_flows.rs"]
mod paths;

fn inspection_fixture(action: &str) -> Fixture {
    match action {
        OBJECT_SIZE => provision("aws", false),
        OBJECT_VERIFY => provision("azure", true),
        OBJECT_FIELDS => fields::fixture("minio"),
        OBJECT_LIST => {
            let row = objects::tests::list_entry("aws");
            objects::CATALOG.set(Some(json!([row]).to_string()));
            Fixture::setup(row, "synthetic-db-value")
        }
        _ => unreachable!(),
    }
}

fn inspection_sample(op: &Operation) -> Projection {
    let data = match op.approval.access.scope {
        Scope::ObjectSize => Observation::Size(81),
        Scope::ObjectVerify => Observation::Matches(false),
        Scope::ObjectList => objects::tests::listing_sample(),
        Scope::ObjectFields => return fields::output(op),
        _ => unreachable!(),
    };
    op.sample_storage(data)
}

#[tokio::test]
async fn r1781_storage_reads_require_the_unchanged_local_approval_before_and_after_publication() {
    for action in [OBJECT_SIZE, OBJECT_VERIFY, OBJECT_FIELDS, OBJECT_LIST] {
        for ready in [false, true] {
            let f = inspection_fixture(action);
            let op = f.storage_operation();
            assert_eq!(reading_id(&op.approval).unwrap(), op.id);
            if ready {
                op.publish(inspection_sample(&op)).unwrap();
                assert!(reading_id(&op.approval).is_err());
            }
            op.ensure_current().unwrap();
            let changed = f
                .owner
                .store_guard()
                .unwrap()
                .conn
                .execute(
                    "UPDATE audit_log SET actor='another-window' WHERE operation_id=?1",
                    [&op.id],
                )
                .unwrap();
            assert_eq!(changed, 1);
            assert!(reading_id(&op.approval).is_err());
            assert!(op.ensure_current().is_err());
            if !ready {
                assert!(op.publish(inspection_sample(&op)).is_err());
                assert!(op.data.lock().unwrap().is_none());
            }
            assert!(!f.invoke(json!({"action":action,"operationId":op.id})).ok);
        }
    }
}

#[tokio::test]
async fn r1782_late_results_cannot_cross_two_approvals_of_the_same_object_or_prefix() {
    for action in [OBJECT_SIZE, OBJECT_VERIFY, OBJECT_FIELDS, OBJECT_LIST] {
        let f = inspection_fixture(action);
        let first = f.storage_operation();
        let late = inspection_sample(&first);
        first.publish(inspection_sample(&first)).unwrap();
        let claim = |op: &Operation| json!({"action":action, "operationId":op.id});
        assert!(f.invoke(claim(&first)).ok);
        let next = f.storage_operation();
        assert_eq!(
            first.approval.resource.digest(),
            next.approval.resource.digest()
        );
        assert_ne!(first.id, next.id);
        assert!(reading_id(&first.approval).is_err());
        assert!(next.publish(late).is_err());
        assert_eq!(reading_id(&next.approval).unwrap(), next.id);
        next.publish(inspection_sample(&next)).unwrap();
        let original = next
            .data
            .lock()
            .unwrap()
            .replace(inspection_sample(&first))
            .unwrap();
        assert!(!f.invoke(claim(&next)).ok);
        assert!(next.data.lock().unwrap().replace(original).is_some());
        assert!(!f.invoke(claim(&first)).ok);
        let response = f.invoke(claim(&next)).result.unwrap();
        assert_eq!(response["operationId"], next.id);
        assert_eq!(response["action"], action);
        assert!(!f.invoke(claim(&next)).ok);
    }
}
