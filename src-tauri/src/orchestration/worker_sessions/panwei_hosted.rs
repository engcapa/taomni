//! Requires an authorized, licensed, disposable loopback PanWeiDB service.
//! No real user data, developer account, GUI session or remote address.
use super::*;

const CASES: &[&str] = &[
    "columns",
    "wrong_host",
    "wrong_leaf",
    "wrong_ca",
    "wrong_release",
    "wrong_role",
    "wrong_database",
    "wrong_schema",
    "wrong_table",
    "wrong_node",
    "wrong_number",
    "missing_column",
    "wide",
    "after",
];

fn instance(case: &str) -> Fixture {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    assert_eq!(
        std::env::var("TAOMNI_QA_PANWEI_DISPOSABLE").as_deref(),
        Ok("licensed-loopback")
    );
    assert!(CASES.contains(&case));
    let [row]: [catalog::Target; 1] = catalog::configured().unwrap().try_into().ok().unwrap();
    let mut expected = panwei::example();
    expected["host"] = json!(if case == "wrong_host" {
        "unlisted.pw.test"
    } else {
        "catalog.pw.test"
    });
    expected["port"] = json!(row.port);
    expected["panwei"] = json!(row.panwei.as_ref().unwrap());
    if case == "wide" {
        expected["principal"] = json!("pw_reader_wide");
    }
    if case == "missing_column" {
        expected["columns"][0] = json!("missing");
    }
    assert!(row.port > 1024 && serde_json::to_value(&row).unwrap() == expected);
    use std::net::ToSocketAddrs;
    let endpoints = (row.host.as_str(), row.port)
        .to_socket_addrs()
        .unwrap()
        .collect::<Vec<_>>();
    assert!(!endpoints.is_empty() && endpoints.iter().all(|s| s.ip().is_loopback()));
    let password = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_PANWEI_PASSWORD").unwrap());
    assert!(password.len() >= 32);
    Fixture::setup(expected, &password)
}

async fn grant(f: &Fixture) -> String {
    let user = f.owner.subscribe("main").unwrap().subscription_id;
    let send = |cmd| execute(f.owner.clone(), "main", f.request(cmd));
    let list = send(json!({"type":"list"})).await.unwrap();
    let row = &list["targets"][0];
    assert_eq!(row["engine"], "panweidb");
    let review=send(json!({"type":"review","targetRef":row["targetRef"],"panweiOwner":user,"route":{"mode":"direct"}})).await.unwrap();
    redacted(&review);
    assert!(&review["target"] == row && review["panweiOwner"] == user);
    let start = json!({"type":"start","confirmed":true,"review":review["review"],"acknowledgePanwei":panwei_flows::consent(&review)});
    let opening = send(start.clone()).await.unwrap();
    assert!(opening["panweiTarget"] == row["targetRef"]);
    assert!(send(start).await.is_err());
    opening["operationId"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux licensed PanWeiDB with isolated PG-mode database and two synthetic roles"]
async fn orchestration_native_panwei_strict_tls_release_authority_and_exact_backend_cancel() {
    let case = std::env::var("TAOMNI_QA_PANWEI_CASE").unwrap();
    let f = instance(&case);
    let id = grant(&f).await;
    let claim = json!({"action":PANWEI,"operationId":id});
    let state = match case.as_str() {
        "columns" | "after" => "ready",
        "wrong_host" | "wrong_leaf" => "failed",
        _ => "permissions",
    };
    wait(&f, &id, state).await;
    if state != "ready" {
        assert!(!f.invoke(claim).ok);
        return;
    }
    assert!(!f.invoke(json!({"action":ACTION,"operationId":id})).ok);
    let answer = f.invoke(claim.clone()).result.unwrap();
    assert!(answer == panwei_flows::expected(&id));
    assert!(!f.invoke(claim).ok);
    wait(&f, &id, "consumed").await;
    if case == "columns" {
        let op = f.operation();
        let outcome = panwei::cancel_probe(op.approval.clone(), op.stop.clone()).await;
        assert!(matches!(outcome, Err(Failure::Cancelled)));
        op.finish("cancelled");
        assert!(!f.invoke(json!({"action":PANWEI,"operationId":op.id})).ok);
        let fresh = grant(&f).await;
        wait(&f, &fresh, "ready").await;
        f.owner.on_vault_locked(now_ms()).unwrap();
        assert!(!f.invoke(json!({"action":PANWEI,"operationId":fresh})).ok);
        println!(
            "PanWeiDB original backend cancelled before timeout and fresh pickup revoked on lock"
        );
    }
}
