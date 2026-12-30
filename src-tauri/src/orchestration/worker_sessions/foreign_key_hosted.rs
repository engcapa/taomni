//! Only the second hosted disposable PostgreSQL 16 loopback fixture.
use super::*;

fn instance(case: &str) -> (Fixture, zeroize::Zeroizing<String>) {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let [one]: [catalog::Target; 1] = catalog::configured().unwrap().try_into().ok().unwrap();
    let mut pin = if case == "legacy" {
        entry()
    } else {
        foreign_key_flows::selected()
    };
    let port = std::env::var("TAOMNI_QA_PG_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    assert!(port > 1024);
    pin["host"] = json!("127.0.0.1");
    pin["port"] = json!(port);
    if case != "legacy" {
        let checked = one.foreign_key.as_ref().unwrap();
        pin["foreignKey"]["sourceOid"] = json!(checked.source_oid);
        pin["foreignKey"]["targetOid"] = json!(checked.target_oid);
        pin["foreignKey"]["constraintOid"] = json!(checked.constraint_oid);
        if case == "reverse" {
            pin["foreignKey"]["columns"] = json!(["label", "external_id"]);
        }
    }
    assert_eq!(serde_json::to_value(one).unwrap(), pin);
    let secret = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_PG_PASSWORD").unwrap());
    assert!(secret.len() >= 32);
    (Fixture::setup(pin, &secret), secret)
}

async fn start_key(f: &Fixture) -> String {
    let owner = f.owner.subscribe("main").unwrap().subscription_id;
    let call = |cmd| execute(f.owner.clone(), "main", f.request(cmd));
    let list = call(json!({"type":"list"})).await.unwrap();
    let reference = &list["targets"][0]["targetRef"];
    let review=call(json!({"type":"review","targetRef":reference,"foreignKeyOwner":owner,"route":{"mode":"direct"}})).await.unwrap();
    redacted(&review);
    assert_eq!(review["foreignKeyOwner"], owner);
    let decision = json!({"type":"start","review":review["review"],"confirmed":true,
      "acknowledgeForeignKey":foreign_key_flows::consent(&review)});
    let result = call(decision.clone()).await.unwrap();
    assert_eq!(result["status"], "started");
    assert_eq!(&result["foreignKeyTarget"], reference);
    assert!(call(decision).await.is_err());
    result["operationId"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux temporary TLS cluster with two private column grants and a real foreign key"]
async fn orchestration_native_postgres_foreign_key_requires_both_tables_order_and_original_oids() {
    let case = std::env::var("TAOMNI_QA_PG_FOREIGN_CASE").unwrap();
    assert!(matches!(
        case.as_str(),
        "accept"
            | "legacy"
            | "reverse"
            | "oid"
            | "extra"
            | "hidden"
            | "missing"
            | "stale"
            | "unvalidated"
            | "set_null"
            | "new"
    ));
    let (f, secret) = instance(&case);
    if case == "legacy" {
        let id = start(&f).await;
        wait(&f, &id, "permissions").await;
        assert!(!f.invoke(json!({"action":ACTION,"operationId":id})).ok);
        return;
    }
    let id = start_key(&f).await;
    let claim = json!({"action":PG_FOREIGN_KEY,"operationId":id});
    if !matches!(case.as_str(), "accept" | "new") {
        wait(&f, &id, "permissions").await;
        assert!(!f.invoke(claim).ok);
        return;
    }
    wait(&f, &id, "ready").await;
    assert!(!f.invoke(json!({"action":PG_INDEXES,"operationId":id})).ok);
    let result = f.invoke(claim.clone()).result.unwrap();
    assert_eq!(result, foreign_key_flows::expected(&id));
    assert!(!f.invoke(claim).ok);
    assert!(!result.to_string().contains(secret.as_str()));
    wait(&f, &id, "consumed").await;
    let next = start_key(&f).await;
    assert_ne!(id, next);
    wait(&f, &next, "ready").await;
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(
        !f.invoke(json!({"action":PG_FOREIGN_KEY,"operationId":next}))
            .ok
    );
}
