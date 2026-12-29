use super::*;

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
        assert!(op.publish(Projection::FileMatch(true)).is_err());
        if verify {
            assert!(op.publish(Projection::ObjectSize(4)).is_err());
            op.publish(Projection::ObjectMatch(true)).unwrap();
        } else {
            assert!(
                op.publish(Projection::ObjectSize(objects::MAX_SIZE + 1))
                    .is_err()
            );
            op.publish(Projection::ObjectSize(4)).unwrap();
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
        op.publish(Projection::ObjectMatch(true)).unwrap();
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
        assert!(next.publish(Projection::ObjectMatch(true)).is_err());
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
