//! Only for the third isolated PostgreSQL suite, with no grants on
//! application data. The owner never grants statistics from a live user DB.
use super::*;

const SUITE: &[&str] = &[
    "unknown",
    "analyzed",
    "stale",
    "column",
    "other",
    "write",
    "member",
    "wrong_db",
    "wrong_schema",
    "wrong_oid",
    "wrong_node",
    "rls",
    "inherits",
    "rewrite",
    "repin",
    "replaced",
    "new",
    "legacy",
];

fn instance(case: &str) -> (Fixture, zeroize::Zeroizing<String>) {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    assert!(SUITE.contains(&case));
    let [catalog]: [catalog::Target; 1] = catalog::configured().unwrap().try_into().ok().unwrap();
    let mut target = if case == "legacy" {
        entry()
    } else {
        stats_flows::selected()
    };
    let port = std::env::var("TAOMNI_QA_PG_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    assert!(port > 1024);
    target["host"] = json!("127.0.0.1");
    target["port"] = json!(port);
    if case != "legacy" {
        target["relationStats"] = json!(catalog.relation_stats.as_ref().unwrap());
    }
    assert_eq!(serde_json::to_value(catalog).unwrap(), target);
    let secret = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_PG_PASSWORD").unwrap());
    assert!(secret.len() >= 32);
    (Fixture::setup(target, &secret), secret)
}

async fn grant(f: &Fixture) -> String {
    let owner = f.owner.subscribe("main").unwrap().subscription_id;
    let invoke = |cmd| execute(f.owner.clone(), "main", f.request(cmd));
    let list = invoke(json!({"type":"list"})).await.unwrap();
    let original = &list["targets"][0];
    assert_eq!(original["columns"], json!([]));
    let review = invoke(
        json!({"type":"review","targetRef":original["targetRef"],"statsOwner":owner,
        "route":{"mode":"direct"}}),
    )
    .await
    .unwrap();
    assert_eq!(&review["target"], original);
    assert_eq!(review["statsOwner"], owner);
    redacted(&review);
    let start = json!({"type":"start","review":review["review"],"confirmed":true,
        "acknowledgeRelationStats":stats_flows::consent(&review)});
    let view = invoke(start.clone()).await.unwrap();
    assert_eq!(view["status"], "started");
    assert_eq!(view["statsTarget"], original["targetRef"]);
    assert!(invoke(start).await.is_err());
    view["operationId"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux PostgreSQL 16 TLS, private disposable heap and a role without business grants"]
async fn orchestration_native_postgres_catalog_stats_excludes_business_access_and_rejects_rewritten_objects()
 {
    let case = std::env::var("TAOMNI_QA_PG_STATS_CASE").unwrap();
    let (f, secret) = instance(&case);
    if case == "legacy" {
        let old = start(&f).await;
        wait(&f, &old, "permissions").await;
        assert!(!f.invoke(json!({"action":ACTION,"operationId":old})).ok);
        return;
    }
    let id = grant(&f).await;
    let claim = json!({"action":PG_STATS,"operationId":id});
    if !matches!(
        case.as_str(),
        "unknown" | "analyzed" | "stale" | "repin" | "new"
    ) {
        wait(&f, &id, "permissions").await;
        assert!(!f.invoke(claim).ok);
        return;
    }
    wait(&f, &id, "ready").await;
    assert!(!f.invoke(json!({"action":ACTION,"operationId":id})).ok);
    let answer = f.invoke(claim.clone()).result.unwrap();
    assert_eq!(
        answer,
        stats_flows::expected(&id, !matches!(case.as_str(), "unknown" | "new"))
    );
    assert!(!answer.to_string().contains(secret.as_str()));
    assert!(!f.invoke(claim).ok);
    wait(&f, &id, "consumed").await;
    if case == "analyzed" {
        // Bind the test-only cancellation probe to an authorized operation
        // before testing a real protocol cancel over the same TLS route.
        let pending = f.operation();
        let stop = pending.stop.clone();
        postgres::cancellation_probe::check(&pending, move || stop.cancel()).await;
        pending.finish("cancelled");
        let again = grant(&f).await;
        wait(&f, &again, "ready").await;
        f.owner.on_vault_locked(now_ms()).unwrap();
        assert!(!f.invoke(json!({"action":PG_STATS,"operationId":again})).ok);
    }
}
